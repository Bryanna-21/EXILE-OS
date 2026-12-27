#include <exile/pkg/package_manager.hpp>
#include <exile/pkg/sha256.hpp>

#include <algorithm>
#include <charconv>
#include <filesystem>
#include <fstream>
#include <set>
#include <sstream>

namespace exile::pkg {
namespace {

bool is_valid_name(std::string_view name) noexcept
{
    if (name.empty() || name.size() > 64)
        return false;
    for (char ch : name) {
        bool ok = (ch >= 'a' && ch <= 'z')
            || (ch >= '0' && ch <= '9')
            || ch == '-' || ch == '_' || ch == '.';
        if (!ok)
            return false;
    }
    return name.front() != '.' && name.front() != '-';
}

std::string_view trim(std::string_view sv) noexcept
{
    while (!sv.empty() && (sv.front() == ' ' || sv.front() == '\t' || sv.front() == '\r'))
        sv.remove_prefix(1);
    while (!sv.empty() && (sv.back() == ' ' || sv.back() == '\t' || sv.back() == '\r'))
        sv.remove_suffix(1);
    return sv;
}

bool parse_u32(std::string_view text, uint32_t& out) noexcept
{
    if (text.empty())
        return false;
    uint32_t value = 0;
    auto [ptr, ec] = std::from_chars(text.data(), text.data() + text.size(), value);
    if (ec != std::errc() || ptr != text.data() + text.size())
        return false;
    out = value;
    return true;
}

bool parse_u64(std::string_view text, uint64_t& out) noexcept
{
    if (text.empty())
        return false;
    uint64_t value = 0;
    auto [ptr, ec] = std::from_chars(text.data(), text.data() + text.size(), value);
    if (ec != std::errc() || ptr != text.data() + text.size())
        return false;
    out = value;
    return true;
}

std::vector<std::string_view> split_csv(std::string_view text)
{
    std::vector<std::string_view> out;
    size_t pos = 0;
    while (pos < text.size()) {
        auto comma = text.find(',', pos);
        auto part = trim(comma == std::string_view::npos ? text.substr(pos) : text.substr(pos, comma - pos));
        if (!part.empty())
            out.push_back(part);
        if (comma == std::string_view::npos)
            break;
        pos = comma + 1;
    }
    return out;
}

std::string lowercase(std::string_view sv)
{
    std::string out(sv);
    for (char& ch : out) {
        if (ch >= 'A' && ch <= 'Z')
            ch = static_cast<char>(ch - 'A' + 'a');
    }
    return out;
}

Error resolve_recursive(
    Repository const& repo,
    std::map<std::string, Manifest, std::less<>> const& installed,
    std::string const& name,
    std::set<std::string>& visiting,
    std::set<std::string>& visited,
    std::vector<Manifest>& order)
{
    if (visited.count(name) != 0)
        return Error::ok;
    if (visiting.count(name) != 0)
        return Error::dependency_cycle;

    Manifest manifest;
    if (!repo.find(name, manifest))
        return Error::not_found;

    visiting.insert(name);
    for (auto const& dep : manifest.depends) {
        Manifest dep_manifest;
        bool in_installed = false;
        auto inst_it = installed.find(dep.name);
        if (inst_it != installed.end()) {
            dep_manifest = inst_it->second;
            in_installed = true;
        }
        Manifest repo_manifest;
        bool in_repo = repo.find(dep.name, repo_manifest);
        if (!in_installed && !in_repo)
            return Error::dependency_missing;

        if (in_installed) {
            if (!dep.satisfied_by(dep_manifest.version))
                return Error::version_mismatch;
            continue;
        }
        if (!dep.satisfied_by(repo_manifest.version))
            return Error::version_mismatch;
        auto err = resolve_recursive(repo, installed, dep.name, visiting, visited, order);
        if (err != Error::ok)
            return err;
    }
    visiting.erase(name);

    if (installed.find(name) == installed.end()) {
        visited.insert(name);
        order.push_back(std::move(manifest));
    }
    return Error::ok;
}

} // namespace

char const* error_name(Error error) noexcept
{
    switch (error) {
    case Error::ok:
        return "ok";
    case Error::invalid_argument:
        return "invalid_argument";
    case Error::invalid_manifest:
        return "invalid_manifest";
    case Error::invalid_version:
        return "invalid_version";
    case Error::not_found:
        return "not_found";
    case Error::already_installed:
        return "already_installed";
    case Error::dependency_missing:
        return "dependency_missing";
    case Error::dependency_cycle:
        return "dependency_cycle";
    case Error::dependency_in_use:
        return "dependency_in_use";
    case Error::version_mismatch:
        return "version_mismatch";
    case Error::conflict:
        return "conflict";
    case Error::integrity_failed:
        return "integrity_failed";
    case Error::size_mismatch:
        return "size_mismatch";
    case Error::downgrade_rejected:
        return "downgrade_rejected";
    case Error::no_rollback_history:
        return "no_rollback_history";
    case Error::io_error:
        return "io_error";
    }
    return "unknown";
}

bool Version::parse(std::string_view text, Version& out) noexcept
{
    text = trim(text);
    auto d1 = text.find('.');
    if (d1 == std::string_view::npos)
        return false;
    auto d2 = text.find('.', d1 + 1);
    if (d2 == std::string_view::npos)
        return false;
    if (text.find('.', d2 + 1) != std::string_view::npos)
        return false;
    Version parsed {};
    if (!parse_u32(text.substr(0, d1), parsed.major))
        return false;
    if (!parse_u32(text.substr(d1 + 1, d2 - d1 - 1), parsed.minor))
        return false;
    if (!parse_u32(text.substr(d2 + 1), parsed.patch))
        return false;
    out = parsed;
    return true;
}

std::string Version::to_string() const
{
    return std::to_string(major) + "." + std::to_string(minor) + "." + std::to_string(patch);
}

int Version::compare(Version const& other) const noexcept
{
    if (major != other.major)
        return major < other.major ? -1 : 1;
    if (minor != other.minor)
        return minor < other.minor ? -1 : 1;
    if (patch != other.patch)
        return patch < other.patch ? -1 : 1;
    return 0;
}

bool Dependency::satisfied_by(Version const& candidate) const noexcept
{
    switch (op) {
    case ConstraintOp::any:
        return true;
    case ConstraintOp::eq:
        return candidate == version;
    case ConstraintOp::ge:
        return candidate >= version;
    case ConstraintOp::le:
        return candidate <= version;
    case ConstraintOp::gt:
        return candidate > version;
    case ConstraintOp::lt:
        return candidate < version;
    }
    return false;
}

bool Dependency::parse(std::string_view text, Dependency& out)
{
    text = trim(text);
    if (text.empty())
        return false;
    size_t op_pos = text.find_first_of("<>=!");
    if (op_pos == std::string_view::npos) {
        if (!is_valid_name(text))
            return false;
        out = Dependency { std::string(text), ConstraintOp::any, {} };
        return true;
    }
    auto pkg_name = trim(text.substr(0, op_pos));
    if (!is_valid_name(pkg_name))
        return false;
    auto rest = text.substr(op_pos);
    ConstraintOp op = ConstraintOp::any;
    if (rest.rfind(">=", 0) == 0) {
        op = ConstraintOp::ge;
        rest.remove_prefix(2);
    } else if (rest.rfind("<=", 0) == 0) {
        op = ConstraintOp::le;
        rest.remove_prefix(2);
    } else if (rest.rfind(">", 0) == 0) {
        op = ConstraintOp::gt;
        rest.remove_prefix(1);
    } else if (rest.rfind("<", 0) == 0) {
        op = ConstraintOp::lt;
        rest.remove_prefix(1);
    } else if (rest.rfind("=", 0) == 0) {
        op = ConstraintOp::eq;
        rest.remove_prefix(1);
    } else {
        return false;
    }
    Version ver {};
    if (!Version::parse(rest, ver))
        return false;
    out = Dependency { std::string(pkg_name), op, ver };
    return true;
}

std::string Dependency::to_string() const
{
    switch (op) {
    case ConstraintOp::any:
        return name;
    case ConstraintOp::eq:
        return name + "=" + version.to_string();
    case ConstraintOp::ge:
        return name + ">=" + version.to_string();
    case ConstraintOp::le:
        return name + "<=" + version.to_string();
    case ConstraintOp::gt:
        return name + ">" + version.to_string();
    case ConstraintOp::lt:
        return name + "<" + version.to_string();
    }
    return name;
}

bool Manifest::valid() const noexcept
{
    if (!is_valid_name(name) || !is_valid_name(arch) || !is_valid_sha256_hex(sha256))
        return false;
    for (auto const& dep : depends) {
        if (!is_valid_name(dep.name)
            || static_cast<uint8_t>(dep.op) > static_cast<uint8_t>(ConstraintOp::lt))
            return false;
    }
    for (auto const& conflict : conflicts) {
        if (!is_valid_name(conflict))
            return false;
    }
    return true;
}

Error Manifest::parse(std::string_view text, Manifest& out)
{
    Manifest parsed {};
    bool has_version = false;
    bool has_size = false;
    std::set<std::string> seen_keys;
    size_t pos = 0;
    while (pos < text.size()) {
        auto nl = text.find('\n', pos);
        auto line = trim(nl == std::string_view::npos ? text.substr(pos) : text.substr(pos, nl - pos));
        pos = (nl == std::string_view::npos) ? text.size() : nl + 1;
        if (line.empty() || line.front() == '#')
            continue;
        auto eq = line.find('=');
        if (eq == std::string_view::npos)
            return Error::invalid_manifest;
        auto key = trim(line.substr(0, eq));
        auto value = trim(line.substr(eq + 1));
        if (key.empty() || !seen_keys.emplace(key).second)
            return Error::invalid_manifest;
        if (key == "name") {
            parsed.name = std::string(value);
        } else if (key == "version") {
            if (!Version::parse(value, parsed.version))
                return Error::invalid_version;
            has_version = true;
        } else if (key == "arch") {
            parsed.arch = std::string(value);
        } else if (key == "description") {
            parsed.description = std::string(value);
        } else if (key == "sha256") {
            parsed.sha256 = lowercase(value);
        } else if (key == "size") {
            if (!parse_u64(value, parsed.size))
                return Error::invalid_manifest;
            has_size = true;
        } else if (key == "depends") {
            for (auto part : split_csv(value)) {
                Dependency dep;
                if (!Dependency::parse(part, dep))
                    return Error::invalid_manifest;
                parsed.depends.push_back(std::move(dep));
            }
        } else if (key == "conflicts") {
            for (auto part : split_csv(value)) {
                if (!is_valid_name(part))
                    return Error::invalid_manifest;
                parsed.conflicts.emplace_back(part);
            }
        } else {
            return Error::invalid_manifest;
        }
    }
    if (!has_version || !has_size || !parsed.valid())
        return Error::invalid_manifest;
    out = std::move(parsed);
    return Error::ok;
}

std::string Manifest::serialize() const
{
    std::ostringstream os;
    os << "name=" << name << "\n";
    os << "version=" << version.to_string() << "\n";
    os << "arch=" << arch << "\n";
    if (!description.empty())
        os << "description=" << description << "\n";
    os << "sha256=" << sha256 << "\n";
    os << "size=" << size << "\n";
    if (!depends.empty()) {
        os << "depends=";
        for (size_t i = 0; i < depends.size(); ++i) {
            if (i > 0)
                os << ",";
            os << depends[i].to_string();
        }
        os << "\n";
    }
    if (!conflicts.empty()) {
        os << "conflicts=";
        for (size_t i = 0; i < conflicts.size(); ++i) {
            if (i > 0)
                os << ",";
            os << conflicts[i];
        }
        os << "\n";
    }
    return os.str();
}

Error Repository::add(Manifest manifest)
{
    if (!manifest.valid())
        return Error::invalid_manifest;
    packages_[manifest.name] = std::move(manifest);
    return Error::ok;
}

Error Repository::load_directory(std::string const& dir_path)
{
    std::error_code ec;
    if (!std::filesystem::is_directory(dir_path, ec))
        return Error::io_error;
    std::map<std::string, Manifest, std::less<>> loaded;
    for (auto const& entry : std::filesystem::directory_iterator(dir_path, ec)) {
        if (ec)
            return Error::io_error;
        bool regular_file = entry.is_regular_file(ec);
        if (ec)
            return Error::io_error;
        if (!regular_file || entry.path().extension() != ".epkgm")
            continue;
        std::ifstream in(entry.path());
        if (!in)
            return Error::io_error;
        std::ostringstream buf;
        buf << in.rdbuf();
        if (!in.good() && !in.eof())
            return Error::io_error;
        Manifest manifest;
        auto err = Manifest::parse(buf.str(), manifest);
        if (err != Error::ok)
            return err;
        if (!loaded.emplace(manifest.name, std::move(manifest)).second)
            return Error::invalid_manifest;
    }
    if (ec)
        return Error::io_error;
    packages_ = std::move(loaded);
    return Error::ok;
}

bool Repository::find(std::string_view name, Manifest& out) const
{
    auto it = packages_.find(name);
    if (it == packages_.end())
        return false;
    out = it->second;
    return true;
}

std::vector<Manifest> Repository::list() const
{
    std::vector<Manifest> out;
    out.reserve(packages_.size());
    for (auto const& [_, m] : packages_)
        out.push_back(m);
    return out;
}

std::vector<Manifest> Repository::search(std::string_view query) const
{
    auto needle = lowercase(query);
    std::vector<Manifest> out;
    for (auto const& [_, m] : packages_) {
        if (lowercase(m.name).find(needle) != std::string::npos
            || lowercase(m.description).find(needle) != std::string::npos) {
            out.push_back(m);
        }
    }
    return out;
}

Error PackageDb::verify_payload(Manifest const& manifest, PayloadProvider const& provider)
{
    if (!provider)
        return Error::invalid_argument;
    std::string bytes;
    if (!provider(manifest, bytes))
        return Error::io_error;
    if (bytes.size() != manifest.size)
        return Error::size_mismatch;
    if (sha256_hex(sha256_bytes(bytes)) != manifest.sha256)
        return Error::integrity_failed;
    return Error::ok;
}

Error PackageDb::plan_install(
    Repository const& repo,
    std::string_view requested,
    std::vector<Manifest>& install_order) const
{
    install_order.clear();
    if (!is_valid_name(requested))
        return Error::invalid_argument;
    if (installed_.find(requested) != installed_.end())
        return Error::already_installed;

    std::set<std::string> visiting;
    std::set<std::string> visited;
    auto err = resolve_recursive(repo, installed_, std::string(requested), visiting, visited, install_order);
    if (err != Error::ok) {
        install_order.clear();
        return err;
    }

    // Check conflicts bidirectionally against installed and planned packages.
    std::set<std::string> final_names;
    for (auto const& [name, _] : installed_)
        final_names.insert(name);
    for (auto const& pkg : install_order)
        final_names.insert(pkg.name);

    for (auto const& pkg : install_order) {
        for (auto const& conflict : pkg.conflicts) {
            if (conflict != pkg.name && final_names.count(conflict) != 0) {
                install_order.clear();
                return Error::conflict;
            }
        }
    }
    for (auto const& [_, inst] : installed_) {
        for (auto const& conflict : inst.conflicts) {
            if (visited.count(conflict) != 0) {
                install_order.clear();
                return Error::conflict;
            }
        }
    }
    return Error::ok;
}

Error PackageDb::install(Repository const& repo, std::string_view requested, PayloadProvider const& provider)
{
    std::vector<Manifest> order;
    auto err = plan_install(repo, requested, order);
    if (err != Error::ok)
        return err;

    // Verify all payloads before committing any state change.
    for (auto const& pkg : order) {
        if ((err = verify_payload(pkg, provider)) != Error::ok)
            return err;
    }
    for (auto& pkg : order)
        installed_[pkg.name] = std::move(pkg);
    return Error::ok;
}

Error PackageDb::upgrade(Repository const& repo, std::string_view name, PayloadProvider const& provider)
{
    auto inst_it = installed_.find(name);
    if (inst_it == installed_.end())
        return Error::not_found;
    Manifest next;
    if (!repo.find(name, next))
        return Error::not_found;
    if (next.version <= inst_it->second.version)
        return Error::downgrade_rejected;

    for (auto const& dep : next.depends) {
        auto dep_it = installed_.find(dep.name);
        if (dep_it == installed_.end())
            return Error::dependency_missing;
        if (!dep.satisfied_by(dep_it->second.version))
            return Error::version_mismatch;
    }
    for (auto const& conflict : next.conflicts) {
        if (conflict != next.name && installed_.find(conflict) != installed_.end())
            return Error::conflict;
    }
    // An upgrade must preserve constraints declared by already-installed dependents.
    for (auto const& [other_name, other] : installed_) {
        if (other_name == name)
            continue;
        for (auto const& dep : other.depends) {
            if (dep.name == name && !dep.satisfied_by(next.version))
                return Error::version_mismatch;
        }
        if (std::find(other.conflicts.begin(), other.conflicts.end(), next.name) != other.conflicts.end())
            return Error::conflict;
    }
    auto err = verify_payload(next, provider);
    if (err != Error::ok)
        return err;

    rollback_[inst_it->first] = inst_it->second;
    inst_it->second = std::move(next);
    return Error::ok;
}

Error PackageDb::remove(std::string_view name)
{
    auto it = installed_.find(name);
    if (it == installed_.end())
        return Error::not_found;
    for (auto const& [other_name, other] : installed_) {
        if (other_name == name)
            continue;
        for (auto const& dep : other.depends) {
            if (dep.name == name)
                return Error::dependency_in_use;
        }
    }
    installed_.erase(it);
    rollback_.erase(std::string(name));
    return Error::ok;
}

Error PackageDb::rollback(std::string_view name)
{
    auto inst_it = installed_.find(name);
    if (inst_it == installed_.end())
        return Error::not_found;
    auto rb_it = rollback_.find(name);
    if (rb_it == rollback_.end())
        return Error::no_rollback_history;
    // Restoring an older version must not invalidate packages installed since the upgrade.
    auto const& candidate = rb_it->second;
    for (auto const& [other_name, other] : installed_) {
        if (other_name == name)
            continue;
        for (auto const& dep : other.depends) {
            if (dep.name == name && !dep.satisfied_by(candidate.version))
                return Error::version_mismatch;
        }
        if (std::find(other.conflicts.begin(), other.conflicts.end(), candidate.name) != other.conflicts.end())
            return Error::conflict;
        if (std::find(candidate.conflicts.begin(), candidate.conflicts.end(), other_name) != candidate.conflicts.end())
            return Error::conflict;
    }
    std::swap(inst_it->second, rb_it->second);
    return Error::ok;
}

Error PackageDb::verify(std::string_view name, PayloadProvider const& provider) const
{
    auto it = installed_.find(name);
    if (it == installed_.end())
        return Error::not_found;
    return verify_payload(it->second, provider);
}

bool PackageDb::find(std::string_view name, Manifest& out) const
{
    auto it = installed_.find(name);
    if (it == installed_.end())
        return false;
    out = it->second;
    return true;
}

bool PackageDb::has_rollback(std::string_view name) const
{
    return rollback_.find(name) != rollback_.end();
}

std::vector<Manifest> PackageDb::installed() const
{
    std::vector<Manifest> out;
    out.reserve(installed_.size());
    for (auto const& [_, m] : installed_)
        out.push_back(m);
    return out;
}

Error PackageDb::save(std::string const& path) const
{
    std::string tmp_path = path + ".tmp";
    std::ofstream out(tmp_path, std::ios::trunc);
    if (!out)
        return Error::io_error;
    for (auto const& [_, m] : installed_)
        out << "[installed]\n"
            << m.serialize() << "\n";
    for (auto const& [_, m] : rollback_)
        out << "[rollback]\n"
            << m.serialize() << "\n";
    out.flush();
    if (!out.good())
        return Error::io_error;
    out.close();
    std::error_code ec;
    std::filesystem::rename(tmp_path, path, ec);
    return ec ? Error::io_error : Error::ok;
}

Error PackageDb::load(std::string const& path)
{
    std::ifstream in(path);
    if (!in)
        return Error::io_error;
    std::map<std::string, Manifest, std::less<>> new_installed;
    std::map<std::string, Manifest, std::less<>> new_rollback;
    std::string section;
    std::ostringstream block;
    auto flush_block = [&]() -> Error {
        if (section.empty())
            return Error::ok;
        auto content = block.str();
        block.str("");
        block.clear();
        if (trim(content).empty())
            return Error::ok;
        Manifest m;
        auto err = Manifest::parse(content, m);
        if (err != Error::ok)
            return err;
        if (section == "installed")
            new_installed[m.name] = std::move(m);
        else if (section == "rollback")
            new_rollback[m.name] = std::move(m);
        else
            return Error::invalid_manifest;
        return Error::ok;
    };

    std::string line;
    while (std::getline(in, line)) {
        auto trimmed = trim(line);
        if (trimmed == "[installed]" || trimmed == "[rollback]") {
            auto err = flush_block();
            if (err != Error::ok)
                return err;
            section = (trimmed == "[installed]") ? "installed" : "rollback";
        } else {
            block << line << "\n";
        }
    }
    auto err = flush_block();
    if (err != Error::ok)
        return err;
    installed_ = std::move(new_installed);
    rollback_ = std::move(new_rollback);
    return Error::ok;
}

} // namespace exile::pkg
