#pragma once

#include <cstdint>
#include <functional>
#include <map>
#include <mutex>
#include <string>
#include <string_view>
#include <vector>

namespace exile::services {

enum class State : std::uint8_t { stopped, starting, running, stopping, failed };
enum class RestartPolicy : std::uint8_t { never, on_failure, always };
enum class Error : std::uint8_t {
    ok, invalid_argument, already_registered, not_found, dependency_missing,
    dependency_cycle, dependency_failed, start_failed, stop_failed, busy
};

struct Definition {
    std::string name;
    std::vector<std::string> dependencies;
    RestartPolicy restart_policy { RestartPolicy::on_failure };
    std::function<bool()> start;
    std::function<bool()> stop;
    std::function<bool()> healthy;
};

struct Snapshot {
    std::string name;
    State state { State::stopped };
    std::uint64_t generation { 0 };
    std::string last_error;
};

// Policy/lifecycle coordinator. Callbacks must be bound to approved EXILE process
// and D6 interfaces by a later target integration adapter.
class Manager final {
public:
    Error register_service(Definition definition);
    Error start(std::string_view name);
    Error stop(std::string_view name);
    Error restart_failed();
    Error health_check();
    bool snapshot(std::string_view name, Snapshot& out) const;
    std::vector<Snapshot> snapshots() const;

private:
    struct Entry { Definition definition; Snapshot status; };
    Error start_locked(const std::string& name, std::vector<std::string>& started,
        std::vector<std::string>& visiting);
    Error stop_locked(const std::string& name, std::vector<std::string>& stopped,
        std::vector<std::string>& visiting);
    void set_state(const std::string& name, State state, std::string error = {});

    mutable std::mutex state_mutex_;
    std::mutex operation_mutex_;
    std::map<std::string, Entry, std::less<>> entries_;
};

const char* error_name(Error) noexcept;
const char* state_name(State) noexcept;

} // namespace exile::services
