#include <exile/services/service_manager.hpp>

#include <algorithm>
#include <utility>

namespace exile::services {

void Manager::record_event_locked(std::string service, State state, std::string detail)
{
    if (events_.size() >= max_events)
        events_.erase(events_.begin());
    events_.push_back(Event { next_event_sequence_++, std::move(service), state, std::move(detail) });
}

void Manager::rollback_started_locked(std::vector<std::string> const& started)
{
    // Roll back only services started by this request, in reverse order.
    for (auto it = started.rbegin(); it != started.rend(); ++it) {
        auto entry = entries_.find(*it);
        if (entry == entries_.end())
            continue;
        set_state(*it, State::stopping, "rollback");
        bool stopped = false;
        try {
            stopped = entry->second.definition.stop();
        } catch (...) {
            stopped = false;
        }
        set_state(*it, stopped ? State::stopped : State::failed,
            stopped ? std::string {} : "rollback stop failed or threw");
    }
}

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
    record_event_locked(name, State::stopped, "registered");
    entries_.emplace(std::move(name), Entry { std::move(definition), std::move(status) });
    return Error::ok;
}

Error Manager::unregister_service(std::string_view name)
{
    if (name.empty())
        return Error::invalid_argument;
    std::lock_guard operation(operation_mutex_);
    std::lock_guard state(state_mutex_);
    auto it = entries_.find(name);
    if (it == entries_.end())
        return Error::not_found;
    auto current = it->second.status.state;
    if (current != State::stopped && current != State::failed)
        return Error::busy;
    for (auto const& [other_name, other] : entries_) {
        if (other_name == name)
            continue;
        if (std::find(other.definition.dependencies.begin(), other.definition.dependencies.end(), name)
            != other.definition.dependencies.end())
            return Error::dependency_in_use;
    }
    record_event_locked(std::string(name), State::stopped, "unregistered");
    entries_.erase(it);
    return Error::ok;
}

void Manager::set_state(std::string const& name, State state, std::string error)
{
    std::lock_guard lock(state_mutex_);
    auto it = entries_.find(name);
    if (it == entries_.end())
        return;
    it->second.status.state = state;
    it->second.status.last_error = error;
    if (state == State::running)
        ++it->second.status.generation;
    record_event_locked(name, state, std::move(error));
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

    rollback_started_locked(started);
    return error;
}

Error Manager::start_all()
{
    std::lock_guard operation(operation_mutex_);
    std::vector<std::string> names;
    names.reserve(entries_.size());
    for (auto const& [name, _] : entries_)
        names.push_back(name);

    std::vector<std::string> started;
    for (auto const& name : names) {
        std::vector<std::string> visiting;
        auto error = start_locked(name, started, visiting);
        if (error != Error::ok) {
            rollback_started_locked(started);
            return error;
        }
    }
    return Error::ok;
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
    {
        std::lock_guard lock(state_mutex_);
        it->second.status.restart_count = 0;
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

Error Manager::stop_all()
{
    std::lock_guard operation(operation_mutex_);
    std::vector<std::string> names;
    names.reserve(entries_.size());
    for (auto const& [name, _] : entries_)
        names.push_back(name);

    Error first_error = Error::ok;
    for (auto const& name : names) {
        std::vector<std::string> stopped;
        std::vector<std::string> visiting;
        auto error = stop_locked(name, stopped, visiting);
        if (error != Error::ok && first_error == Error::ok)
            first_error = error;
    }
    return first_error;
}

Error Manager::restart_failed()
{
    std::lock_guard operation(operation_mutex_);
    std::vector<std::string> candidates;
    bool limit_hit = false;
    {
        std::lock_guard lock(state_mutex_);
        for (auto& [name, entry] : entries_) {
            if (entry.status.state != State::failed
                || entry.definition.restart_policy == RestartPolicy::never)
                continue;
            if (entry.status.restart_count >= entry.definition.max_restarts) {
                entry.status.last_error = "restart limit reached";
                record_event_locked(name, State::failed, "restart limit reached");
                limit_hit = true;
                continue;
            }
            candidates.push_back(name);
        }
    }
    Error first_error = limit_hit ? Error::restart_limit_reached : Error::ok;
    for (auto const& name : candidates) {
        {
            std::lock_guard lock(state_mutex_);
            auto it = entries_.find(name);
            if (it == entries_.end())
                continue;
            ++it->second.status.restart_count;
            record_event_locked(name, State::starting, "restart attempt");
        }
        std::vector<std::string> started;
        std::vector<std::string> visiting;
        auto error = start_locked(name, started, visiting);
        if (error != Error::ok && first_error == Error::ok)
            first_error = error;
    }
    return first_error;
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

bool Manager::is_running(std::string_view name) const
{
    std::lock_guard lock(state_mutex_);
    auto it = entries_.find(name);
    return it != entries_.end() && it->second.status.state == State::running;
}

std::vector<std::string> Manager::running_services() const
{
    std::lock_guard lock(state_mutex_);
    std::vector<std::string> result;
    for (auto const& [name, entry] : entries_) {
        if (entry.status.state == State::running)
            result.push_back(name);
    }
    return result;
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

std::vector<Event> Manager::events() const
{
    std::lock_guard lock(state_mutex_);
    return events_;
}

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
    case Error::dependency_in_use:
        return "dependency_in_use";
    case Error::start_failed:
        return "start_failed";
    case Error::stop_failed:
        return "stop_failed";
    case Error::restart_limit_reached:
        return "restart_limit_reached";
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
