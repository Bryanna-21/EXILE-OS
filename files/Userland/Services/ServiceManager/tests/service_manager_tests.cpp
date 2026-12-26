#include <exile/services/service_manager.hpp>

#include <atomic>
#include <cstdlib>
#include <iostream>
#include <stdexcept>
#include <string>
#include <thread>
#include <vector>

using namespace exile::services;

namespace {

void check(bool condition, char const* expr, int line)
{
    if (!condition) {
        std::cerr << "FAIL line " << line << ": " << expr << '\n';
        std::exit(1);
    }
}

#define EXPECT(cond) check((cond), #cond, __LINE__)

void test_dependency_order_and_reverse_stop()
{
    Manager mgr;
    std::vector<std::string> log;

    auto mk = [&](std::string name, std::vector<std::string> deps) {
        return Definition {
            name,
            std::move(deps),
            RestartPolicy::on_failure,
            3,
            [&log, name] {
                log.push_back("start:" + name);
                return true;
            },
            [&log, name] {
                log.push_back("stop:" + name);
                return true;
            },
            {}
        };
    };

    EXPECT(mgr.register_service(mk("storage", {})) == Error::ok);
    EXPECT(mgr.register_service(mk("network", { "storage" })) == Error::ok);
    EXPECT(mgr.register_service(mk("pkg", { "storage", "network" })) == Error::ok);

    EXPECT(mgr.start("pkg") == Error::ok);
    EXPECT((log == std::vector<std::string> { "start:storage", "start:network", "start:pkg" }));
    EXPECT(mgr.is_running("storage"));
    EXPECT(mgr.is_running("network"));
    EXPECT(mgr.is_running("pkg"));
    EXPECT((mgr.running_services() == std::vector<std::string> { "network", "pkg", "storage" }));

    log.clear();
    EXPECT(mgr.stop("storage") == Error::ok);
    EXPECT(log.size() == 3);
    EXPECT(log.back() == "stop:storage");
    EXPECT(!mgr.is_running("storage"));
    EXPECT(!mgr.is_running("network"));
    EXPECT(!mgr.is_running("pkg"));
}

void test_cycle_and_missing_dependency_rejected()
{
    Manager mgr;
    auto noop = [] { return true; };

    EXPECT(mgr.register_service(Definition { "a", { "b" }, RestartPolicy::never, 0, noop, noop, {} }) == Error::ok);
    EXPECT(mgr.register_service(Definition { "b", { "a" }, RestartPolicy::never, 0, noop, noop, {} }) == Error::ok);
    EXPECT(mgr.start("a") == Error::dependency_cycle);

    EXPECT(mgr.register_service(Definition { "orphan", { "ghost" }, RestartPolicy::never, 0, noop, noop, {} }) == Error::ok);
    EXPECT(mgr.start("orphan") == Error::dependency_missing);
}

void test_rollback_on_start_failure()
{
    Manager mgr;
    std::vector<std::string> log;

    EXPECT(mgr.register_service(Definition {
               "base",
               {},
               RestartPolicy::on_failure,
               3,
               [&] {
                   log.push_back("start:base");
                   return true;
               },
               [&] {
                   log.push_back("stop:base");
                   return true;
               },
               {} })
        == Error::ok);

    EXPECT(mgr.register_service(Definition {
               "boom",
               { "base" },
               RestartPolicy::on_failure,
               3,
               [&]() -> bool {
                   log.push_back("start:boom");
                   throw std::runtime_error("boom");
               },
               [&] {
                   log.push_back("stop:boom");
                   return true;
               },
               {} })
        == Error::ok);

    EXPECT(mgr.start("boom") == Error::start_failed);
    EXPECT((log == std::vector<std::string> { "start:base", "start:boom", "stop:base" }));
    EXPECT(!mgr.is_running("base"));
    Snapshot snap;
    EXPECT(mgr.snapshot("boom", snap));
    EXPECT(snap.state == State::failed);
}

void test_bounded_restarts_and_health_checks()
{
    Manager mgr;
    int starts = 0;
    bool healthy = true;
    bool allow_start = false;

    EXPECT(mgr.register_service(Definition {
               "svc",
               {},
               RestartPolicy::on_failure,
               2,
               [&] {
                   ++starts;
                   return allow_start;
               },
               [] { return true; },
               [&] { return healthy; } })
        == Error::ok);

    EXPECT(mgr.start("svc") == Error::start_failed);
    EXPECT(mgr.restart_failed() == Error::start_failed);
    EXPECT(mgr.restart_failed() == Error::start_failed);
    EXPECT(mgr.restart_failed() == Error::restart_limit_reached);
    EXPECT(starts == 3);

    Snapshot snap;
    EXPECT(mgr.snapshot("svc", snap));
    EXPECT(snap.restart_count == 2);

    // Manual stop clears restart accounting so a repaired service can run again.
    allow_start = true;
    EXPECT(mgr.stop("svc") == Error::ok);
    EXPECT(mgr.start("svc") == Error::ok);
    EXPECT(mgr.snapshot("svc", snap));
    EXPECT(snap.restart_count == 0);
    EXPECT(snap.state == State::running);

    // Failed health check marks running service failed, and restart_failed recovers it.
    healthy = false;
    EXPECT(mgr.health_check() == Error::ok);
    EXPECT(mgr.snapshot("svc", snap));
    EXPECT(snap.state == State::failed);

    healthy = true;
    EXPECT(mgr.restart_failed() == Error::ok);
    EXPECT(mgr.is_running("svc"));
}

void test_unregister_and_batch_lifecycle()
{
    Manager mgr;
    auto noop = [] { return true; };

    EXPECT(mgr.register_service(Definition { "core", {}, RestartPolicy::never, 0, noop, noop, {} }) == Error::ok);
    EXPECT(mgr.register_service(Definition { "app", { "core" }, RestartPolicy::never, 0, noop, noop, {} }) == Error::ok);

    EXPECT(mgr.unregister_service("core") == Error::dependency_in_use);
    EXPECT(mgr.start_all() == Error::ok);
    EXPECT(mgr.is_running("core"));
    EXPECT(mgr.is_running("app"));
    EXPECT(mgr.unregister_service("app") == Error::busy);

    EXPECT(mgr.stop_all() == Error::ok);
    EXPECT(mgr.running_services().empty());
    EXPECT(mgr.unregister_service("app") == Error::ok);
    EXPECT(mgr.unregister_service("core") == Error::ok);
    EXPECT(mgr.unregister_service("core") == Error::not_found);
}

void test_event_ring_buffer_is_bounded()
{
    Manager mgr;
    auto noop = [] { return true; };
    EXPECT(mgr.register_service(Definition { "tick", {}, RestartPolicy::never, 0, noop, noop, {} }) == Error::ok);

    for (int i = 0; i < 60; ++i) {
        EXPECT(mgr.start("tick") == Error::ok);
        EXPECT(mgr.stop("tick") == Error::ok);
    }

    auto events = mgr.events();
    EXPECT(events.size() == Manager::max_events);
    for (std::size_t i = 1; i < events.size(); ++i)
        EXPECT(events[i].sequence > events[i - 1].sequence);
}

void test_concurrent_snapshots_and_lifecycle()
{
    Manager mgr;
    std::atomic<bool> done { false };
    auto noop = [] { return true; };
    EXPECT(mgr.register_service(Definition { "worker", {}, RestartPolicy::on_failure, 3, noop, noop, noop }) == Error::ok);

    std::thread reader([&] {
        while (!done.load(std::memory_order_acquire)) {
            auto snaps = mgr.snapshots();
            EXPECT(snaps.size() == 1);
            (void)mgr.events();
            (void)mgr.running_services();
        }
    });

    for (int i = 0; i < 50; ++i) {
        EXPECT(mgr.start("worker") == Error::ok);
        EXPECT(mgr.health_check() == Error::ok);
        EXPECT(mgr.stop("worker") == Error::ok);
    }
    done.store(true, std::memory_order_release);
    reader.join();
}

} // namespace

int main()
{
    test_dependency_order_and_reverse_stop();
    test_cycle_and_missing_dependency_rejected();
    test_rollback_on_start_failure();
    test_bounded_restarts_and_health_checks();
    test_unregister_and_batch_lifecycle();
    test_event_ring_buffer_is_bounded();
    test_concurrent_snapshots_and_lifecycle();
    std::cout << "All ServiceManager tests passed.\n";
    return 0;
}
