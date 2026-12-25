#include <exile/services/service_manager.hpp>

#include <cassert>
#include <string>
#include <vector>

using namespace exile::services;

int main()
{
    Manager manager;
    std::vector<std::string> events;
    auto make = [&](std::string name, std::vector<std::string> deps = {}) {
        Definition definition;
        definition.name = std::move(name);
        definition.dependencies = std::move(deps);
        definition.start = [&, n = definition.name] { events.push_back("+" + n); return true; };
        definition.stop = [&, n = definition.name] { events.push_back("-" + n); return true; };
        definition.healthy = [] { return true; };
        return definition;
    };

    assert(manager.register_service(make("device")) == Error::ok);
    assert(manager.register_service(make("storage", { "device" })) == Error::ok);
    assert(manager.register_service(make("filesystem", { "storage" })) == Error::ok);
    assert(manager.register_service(make("filesystem")) == Error::already_registered);
    assert(manager.start("filesystem") == Error::ok);
    assert((events == std::vector<std::string> { "+device", "+storage", "+filesystem" }));

    Snapshot status;
    assert(manager.snapshot("filesystem", status));
    assert(status.state == State::running && status.generation == 1);
    assert(manager.stop("device") == Error::ok);
    assert((events == std::vector<std::string> {
        "+device", "+storage", "+filesystem", "-filesystem", "-storage", "-device" }));

    Definition cycle_a = make("cycle-a", { "cycle-b" });
    Definition cycle_b = make("cycle-b", { "cycle-a" });
    assert(manager.register_service(std::move(cycle_a)) == Error::ok);
    assert(manager.register_service(std::move(cycle_b)) == Error::ok);
    assert(manager.start("cycle-a") == Error::dependency_cycle);

    Definition broken = make("broken");
    broken.start = [] { return false; };
    assert(manager.register_service(std::move(broken)) == Error::ok);
    assert(manager.start("broken") == Error::start_failed);
    assert(manager.snapshot("broken", status) && status.state == State::failed);
    assert(manager.health_check() == Error::ok);

    Manager rollback_manager;
    std::vector<std::string> rollback_events;
    Definition prerequisite;
    prerequisite.name = "prerequisite";
    prerequisite.start = [&] { rollback_events.push_back("+prerequisite"); return true; };
    prerequisite.stop = [&] { rollback_events.push_back("-prerequisite"); return true; };
    assert(rollback_manager.register_service(std::move(prerequisite)) == Error::ok);
    Definition failing_app;
    failing_app.name = "failing-app";
    failing_app.dependencies = { "prerequisite" };
    failing_app.start = [&] { rollback_events.push_back("+failing-app"); return false; };
    failing_app.stop = [] { return true; };
    assert(rollback_manager.register_service(std::move(failing_app)) == Error::ok);
    assert(rollback_manager.start("failing-app") == Error::start_failed);
    assert((rollback_events == std::vector<std::string> {
        "+prerequisite", "+failing-app", "-prerequisite" }));
    assert(rollback_manager.snapshot("prerequisite", status));
    assert(status.state == State::stopped);

    Definition missing = make("missing-dependency", { "does-not-exist" });
    assert(rollback_manager.register_service(std::move(missing)) == Error::ok);
    assert(rollback_manager.start("missing-dependency") == Error::dependency_missing);
    return 0;
}
