#pragma once

#include <cstdint>
#include <functional>
#include <map>
#include <mutex>
#include <string>
#include <string_view>
#include <vector>

namespace exile::services {

enum class State : std::uint8_t { stopped,
    starting,
    running,
    stopping,
    failed };
enum class RestartPolicy : std::uint8_t { never,
    on_failure,
    always };
enum class Error : std::uint8_t {
    ok,
    invalid_argument,
    already_registered,
    not_found,
    dependency_missing,
    dependency_cycle,
    dependency_failed,
    dependency_in_use,
    start_failed,
    stop_failed,
    restart_limit_reached,
    busy
};

struct Definition {
    std::string name;
    std::vector<std::string> dependencies;
    RestartPolicy restart_policy { RestartPolicy::on_failure };
    std::uint32_t max_restarts { 3 };
    std::function<bool()> start;
    std::function<bool()> stop;
    std::function<bool()> healthy;
};

struct Snapshot {
    std::string name;
    State state { State::stopped };
    std::uint64_t generation { 0 };
    std::uint32_t restart_count { 0 };
    std::string last_error;
};

struct Event {
    std::uint64_t sequence { 0 };
    std::string service;
    State state { State::stopped };
    std::string detail;
};

// Policy/lifecycle coordinator. Callbacks must be bound to approved EXILE process
// and D6 interfaces by a later target integration adapter.
class Manager final {
public:
    static constexpr std::size_t max_events = 128;

    Error register_service(Definition definition);
    Error unregister_service(std::string_view name);
    Error start(std::string_view name);
    Error stop(std::string_view name);
    Error start_all();
    Error stop_all();
    Error restart_failed();
    Error health_check();
    bool is_running(std::string_view name) const;
    std::vector<std::string> running_services() const;
    bool snapshot(std::string_view name, Snapshot& out) const;
    std::vector<Snapshot> snapshots() const;
    std::vector<Event> events() const;

private:
    struct Entry {
        Definition definition;
        Snapshot status;
    };
    Error start_locked(std::string const& name, std::vector<std::string>& started,
        std::vector<std::string>& visiting);
    Error stop_locked(std::string const& name, std::vector<std::string>& stopped,
        std::vector<std::string>& visiting);
    void set_state(std::string const& name, State state, std::string error = {});
    void record_event_locked(std::string service, State state, std::string detail);
    void rollback_started_locked(std::vector<std::string> const& started);

    mutable std::mutex state_mutex_;
    std::mutex operation_mutex_;
    std::map<std::string, Entry, std::less<>> entries_;
    std::vector<Event> events_;
    std::uint64_t next_event_sequence_ { 1 };
};

char const* error_name(Error) noexcept;
char const* state_name(State) noexcept;

} // namespace exile::services
