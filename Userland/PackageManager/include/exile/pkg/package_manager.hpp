#pragma once

#include <cstdint>
#include <functional>
#include <map>
#include <string>
#include <string_view>
#include <vector>

namespace exile::pkg {

enum class Error : uint8_t {
    ok,
    invalid_argument,
    invalid_manifest,
    invalid_version,
    not_found,
    already_installed,
    dependency_missing,
    dependency_cycle,
    dependency_in_use,
    version_mismatch,
    conflict,
    integrity_failed,
    size_mismatch,
    downgrade_rejected,
    no_rollback_history,
    io_error
};

char const* error_name(Error error) noexcept;

struct Version {
    uint32_t major { 0 };
    uint32_t minor { 0 };
    uint32_t patch { 0 };

    static bool parse(std::string_view text, Version& out) noexcept;
    std::string to_string() const;
    int compare(Version const& other) const noexcept;
    bool operator==(Version const& other) const noexcept { return compare(other) == 0; }
    bool operator!=(Version const& other) const noexcept { return compare(other) != 0; }
    bool operator<(Version const& other) const noexcept { return compare(other) < 0; }
    bool operator<=(Version const& other) const noexcept { return compare(other) <= 0; }
    bool operator>(Version const& other) const noexcept { return compare(other) > 0; }
    bool operator>=(Version const& other) const noexcept { return compare(other) >= 0; }
};

enum class ConstraintOp : uint8_t {
    any,
    eq,
    ge,
    le,
    gt,
    lt
};

struct Dependency {
    std::string name;
    ConstraintOp op { ConstraintOp::any };
    Version version {};

    bool satisfied_by(Version const& candidate) const noexcept;
    static bool parse(std::string_view text, Dependency& out);
    std::string to_string() const;
};

struct Manifest {
    std::string name;
    Version version {};
    std::string arch;
    std::string description;
    std::string sha256;
    uint64_t size { 0 };
    std::vector<Dependency> depends;
    std::vector<std::string> conflicts;

    static Error parse(std::string_view text, Manifest& out);
    std::string serialize() const;
    bool valid() const noexcept;
};

using PayloadProvider = std::function<bool(Manifest const&, std::string& bytes_out)>;

class Repository final {
public:
    Error add(Manifest manifest);
    Error load_directory(std::string const& dir_path);
    bool find(std::string_view name, Manifest& out) const;
    std::vector<Manifest> list() const;
    std::vector<Manifest> search(std::string_view query) const;

private:
    std::map<std::string, Manifest, std::less<>> packages_;
};

class PackageDb final {
public:
    // Resolve deterministic topological install order for `requested` and its
    // transitive dependencies, checking missing deps, version constraints,
    // cycles, and conflicts with already-installed or planned packages.
    Error plan_install(Repository const& repo, std::string_view requested, std::vector<Manifest>& install_order) const;

    Error install(Repository const& repo, std::string_view requested, PayloadProvider const& provider);
    Error upgrade(Repository const& repo, std::string_view name, PayloadProvider const& provider);
    Error remove(std::string_view name);
    Error rollback(std::string_view name);
    Error verify(std::string_view name, PayloadProvider const& provider) const;

    bool find(std::string_view name, Manifest& out) const;
    bool has_rollback(std::string_view name) const;
    std::vector<Manifest> installed() const;

    Error save(std::string const& path) const;
    Error load(std::string const& path);

private:
    static Error verify_payload(Manifest const& manifest, PayloadProvider const& provider);

    std::map<std::string, Manifest, std::less<>> installed_;
    std::map<std::string, Manifest, std::less<>> rollback_;
};

} // namespace exile::pkg
