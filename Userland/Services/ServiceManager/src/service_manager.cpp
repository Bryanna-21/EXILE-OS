#include <exile/services/service_manager.hpp>

#include <algorithm>
#include <utility>

namespace exile::services {

Error Manager::register_service(Definition definition)
{
    if (definition.name.empty() || !definition.start || !definition.stop)
        return Error::invalid_argument;
    std::lock_guard operation(operation_mutex_);
    std::lock_guard state(state_mutex_);
    if (entries_.find(definition.name) != entries_.end())
        return Error::already_registered;
    auto name = definition.name;
    Snapshot status;
    status.name = name;
    entries_.emplace(std::move(name), Entry { std::move(definition), std::move(status) });
    return Error::ok;
}

void Manager::set_state(std::string const& name, State state, std::string error)
{
    std::lock_guard lock(state_mutex_);
    auto it = entries_.find(name);
    if (it == entries_.end())
        return;
    it->second.status.state = state;
    it->second.status.last_error = std::move(error);
    if (state == State::running)
        ++it->second.status.generation;
}

Error Manager::start_locked(std::string const& name, std::vector<std::string>& started,
    std::vector<std::string>& visiting)
{
    auto it = entries_.find(name);
    if (it == entries_.end())
        return Error::not_found;
    if (std::find(visiting.begin(), visiting.end(), name) != visiting.end())
        return Error::dependency_cycle;
    {
        std::lock_guard lock(state_mutex_);
        auto state = it->second.status.state;
        if (state == State::running)
            return Error::ok;
        if (state == State::starting || state == State::stopping)
            return Error::busy;
    }

    visiting.push_back(name);
    for (auto const& dependency : it->second.definition.dependencies) {
        auto error = start_locked(dependency, started, visiting);
        if (error != Error::ok) {
            visiting.pop_back();
            if (error == Error::dependency_cycle)
                return error;
            return error == Error::not_found ? Error::dependency_missing : Error::dependency_failed;
        }
    }
    visiting.pop_back();

    set_state(name, State::starting);
    bool success = false;
    try {
        success = it->second.definition.start();
    } catch (...) {
        success = false;
    }
    if (!success) {
        set_state(name, State::failed, "start callback failed or threw");
        return Error::start_failed;
    }
    set_state(name, State::running);
    started.push_back(name);
    return Error::ok;
}

Error Manager::start(std::string_view requested)
{
    if (requested.empty())
        return Error::invalid_argument;
    std::lock_guard operation(operation_mutex_);
    std::vector<std::string> started;
    std::vector<std::string> visiting;
    auto error = start_locked(std::string(requested), started, visiting);
    if (error == Error::ok)
        return error;

    // Roll back only services started by this request, in reverse order.
    for (auto it = started.rbegin(); it != started.rend(); ++it) {
        auto entry = entries_.find(*it);
        if (entry == entries_.end())
            continue;
        set_state(*it, State::stopping);
        bool stopped = false;
        try {
            stopped = entry->second.definition.stop();
        } catch (...) {
            stopped = false;
        }
        set_state(*it, stopped ? State::stopped : State::failed,
            stopped ? std::string {} : "rollback stop failed or threw");
    }
    return error;
}

Error Manager::stop_locked(std::string const& name, std::vector<std::string>& stopped,
    std::vector<std::string>& visiting)
{
    auto it = entries_.find(name);
    if (it == entries_.end())
        return Error::not_found;
    if (std::find(visiting.begin(), visiting.end(), name) != visiting.end())
        return Error::dependency_cycle;
    visiting.push_back(name);

    // Dependents must stop before the service they rely on.
    for (auto const& [other_name, other] : entries_) {
        if (std::find(other.definition.dependencies.begin(), other.definition.dependencies.end(), name)
            == other.definition.dependencies.end())
            continue;
        State dependent_state;
        {
            std::lock_guard lock(state_mutex_);
            dependent_state = other.status.state;
        }
        if (dependent_state == State::running) {
            auto error = stop_locked(other_name, stopped, visiting);
            if (error != Error::ok) {
                visiting.pop_back();
                return error;
            }
        }
    }
    visiting.pop_back();

    {
        std::lock_guard lock(state_mutex_);
        if (it->second.status.state == State::stopped)
            return Error::ok;
        if (it->second.status.state != State::running && it->second.status.state != State::failed)
            return Error::busy;
    }
    set_state(name, State::stopping);
    bool success = false;
    try {
        success = it->second.definition.stop();
    } catch (...) {
        success = false;
    }
    if (!success) {
        set_state(name, State::failed, "stop callback failed or threw");
        return Error::stop_failed;
    }
    set_state(name, State::stopped);
    stopped.push_back(name);
    return Error::ok;
}

Error Manager::stop(std::string_view requested)
{
    if (requested.empty())
        return Error::invalid_argument;
    std::lock_guard operation(operation_mutex_);
    std::vector<std::string> stopped;
    std::vector<std::string> visiting;
    return stop_locked(std::string(requested), stopped, visiting);
}

Error Manager::restart_failed()
{
    std::lock_guard operation(operation_mutex_);
    std::vector<std::string> candidates;
    {
        std::lock_guard lock(state_mutex_);
        for (auto const& [name, entry] : entries_) {
            if (entry.status.state == State::failed
                && entry.definition.restart_policy != RestartPolicy::never)
                candidates.push_back(name);
        }
    }
    for (auto const& name : candidates) {
        std::vector<std::string> started;
        std::vector<std::string> visiting;
        auto error = start_locked(name, started, visiting);
        if (error != Error::ok)
            return error;
    }
    return Error::ok;
}

Error Manager::health_check()
{
    std::lock_guard operation(operation_mutex_);
    for (auto& [name, entry] : entries_) {
        State current;
        {
            std::lock_guard lock(state_mutex_);
            current = entry.status.state;
        }
        if (current != State::running || !entry.definition.healthy)
            continue;
        bool healthy = false;
        try {
            healthy = entry.definition.healthy();
        } catch (...) {
            healthy = false;
        }
        if (!healthy)
            set_state(name, State::failed, "health callback reported failure");
    }
    return Error::ok;
}

bool Manager::snapshot(std::string_view name, Snapshot& out) const
{
    std::lock_guard lock(state_mutex_);
    auto it = entries_.find(name);
    if (it == entries_.end())
        return false;
    out = it->second.status;
    return true;
}

std::vector<Snapshot> Manager::snapshots() const
{
    std::lock_guard lock(state_mutex_);
    std::vector<Snapshot> result;
    result.reserve(entries_.size());
    for (auto const& [_, entry] : entries_)
        result.push_back(entry.status);
    return result;
}

// Keep error names stable for diagnostics and audit output.
char const* error_name(Error error) noexcept
{
    switch (error) {
    case Error::ok:
        return "ok";
    case Error::invalid_argument:
        return "invalid_argument";
    case Error::already_registered:
        return "already_registered";
    case Error::not_found:
        return "not_found";
    case Error::dependency_missing:
        return "dependency_missing";
    case Error::dependency_cycle:
        return "dependency_cycle";
    case Error::dependency_failed:
        return "dependency_failed";
    case Error::start_failed:
        return "start_failed";
    case Error::stop_failed:
        return "stop_failed";
    case Error::busy:
        return "busy";
    }
    return "unknown";
}

char const* state_name(State state) noexcept
{
    switch (state) {
    case State::stopped:
        return "stopped";
    case State::starting:
        return "starting";
    case State::running:
        return "running";
    case State::stopping:
        return "stopping";
    case State::failed:
        return "failed";
    }
    return "unknown";
}

} // namespace exile::services
