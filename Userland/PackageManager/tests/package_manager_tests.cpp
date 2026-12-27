#include <exile/pkg/package_manager.hpp>
#include <exile/pkg/sha256.hpp>

#include <cstdlib>
#include <filesystem>
#include <iostream>
#include <map>
#include <string>
#include <vector>

using namespace exile::pkg;

namespace {

void check(bool condition, char const* expr, int line)
{
    if (!condition) {
        std::cerr << "FAIL line " << line << ": " << expr << '\n';
        std::exit(1);
    }
}

#define EXPECT(cond) check((cond), #cond, __LINE__)

Manifest make_pkg(
    std::string name,
    std::string version,
    std::string payload,
    std::string depends = "",
    std::string conflicts = "")
{
    std::string text = "name=" + name + "\n"
        + "version=" + version + "\n"
        + "arch=x86_64\n"
        + "sha256=" + sha256_hex(sha256_bytes(payload)) + "\n"
        + "size=" + std::to_string(payload.size()) + "\n";
    if (!depends.empty())
        text += "depends=" + depends + "\n";
    if (!conflicts.empty())
        text += "conflicts=" + conflicts + "\n";
    Manifest m;
    EXPECT(Manifest::parse(text, m) == Error::ok);
    return m;
}

void test_sha256_nist_vectors()
{
    EXPECT(sha256_hex(sha256_bytes("")) == "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    EXPECT(sha256_hex(sha256_bytes("abc")) == "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    EXPECT(sha256_hex(sha256_bytes("abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"))
        == "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1");
}

void test_manifest_validation_rejects_ambiguous_metadata()
{
    auto digest = sha256_hex(sha256_bytes("payload"));
    std::string valid = "name=sample\nversion=1.0.0\narch=x86_64\nsha256="
        + digest + "\nsize=7\n";
    Manifest parsed;
    EXPECT(Manifest::parse(valid, parsed) == Error::ok);

    EXPECT(Manifest::parse(
               "name=sample\nname=other\nversion=1.0.0\narch=x86_64\nsha256="
                   + digest + "\nsize=7\n",
               parsed)
        == Error::invalid_manifest);
    EXPECT(Manifest::parse(
               "name=sample\nversion=1.0.0\narch=x86_64\nsha256=" + digest + "\n",
               parsed)
        == Error::invalid_manifest);

    auto invalid_dependency = make_pkg("sample", "1.0.0", "payload");
    invalid_dependency.depends.push_back(Dependency { "../escape", ConstraintOp::any, {} });
    Repository repo;
    EXPECT(repo.add(std::move(invalid_dependency)) == Error::invalid_manifest);
}

void test_version_and_constraints()
{
    Version a, b;
    EXPECT(Version::parse("1.2.3", a));
    EXPECT(Version::parse("1.2.10", b));
    EXPECT(a < b);
    EXPECT(!Version::parse("1.2", a));

    Dependency dep;
    EXPECT(Dependency::parse("libcore>=1.2.0", dep));
    EXPECT(dep.satisfied_by(a));
    EXPECT(!dep.satisfied_by(Version { 1, 1, 9 }));
}

void test_dependency_resolution_cycles_and_conflicts()
{
    Repository repo;
    std::map<std::string, std::string> blobs = {
        { "libc", "libc-payload" },
        { "libnet", "libnet-payload" },
        { "browser", "browser-payload" },
        { "alt-net", "alt-net-payload" },
        { "cyc-a", "a" },
        { "cyc-b", "b" },
    };

    EXPECT(repo.add(make_pkg("libc", "1.0.0", blobs["libc"])) == Error::ok);
    EXPECT(repo.add(make_pkg("libnet", "2.1.0", blobs["libnet"], "libc>=1.0.0")) == Error::ok);
    EXPECT(repo.add(make_pkg("browser", "0.9.0", blobs["browser"], "libnet>=2.0.0,libc>=1.0.0")) == Error::ok);
    EXPECT(repo.add(make_pkg("alt-net", "1.0.0", blobs["alt-net"], "", "libnet")) == Error::ok);
    EXPECT(repo.add(make_pkg("cyc-a", "1.0.0", blobs["cyc-a"], "cyc-b")) == Error::ok);
    EXPECT(repo.add(make_pkg("cyc-b", "1.0.0", blobs["cyc-b"], "cyc-a")) == Error::ok);

    PackageDb db;
    auto provider = [&](Manifest const& m, std::string& out) {
        auto it = blobs.find(m.name);
        if (it == blobs.end())
            return false;
        out = it->second;
        return true;
    };

    std::vector<Manifest> plan;
    EXPECT(db.plan_install(repo, "browser", plan) == Error::ok);
    EXPECT(plan.size() == 3);
    EXPECT(plan[0].name == "libc");
    EXPECT(plan[1].name == "libnet");
    EXPECT(plan[2].name == "browser");

    EXPECT(db.plan_install(repo, "cyc-a", plan) == Error::dependency_cycle);

    // Tampered payload must abort the whole transaction cleanly.
    auto bad_provider = [&](Manifest const& m, std::string& out) {
        out = (m.name == "libnet") ? "TAMPERED!!!!!!" : blobs[m.name];
        return true;
    };
    EXPECT(db.install(repo, "browser", bad_provider) == Error::integrity_failed);
    EXPECT(db.installed().empty());

    // Valid install succeeds atomically.
    EXPECT(db.install(repo, "browser", provider) == Error::ok);
    EXPECT(db.installed().size() == 3);
    EXPECT(db.verify("browser", provider) == Error::ok);
    EXPECT(db.install(repo, "alt-net", provider) == Error::conflict);
    EXPECT(db.remove("libc") == Error::dependency_in_use);
}

void test_upgrade_rollback_and_persistence()
{
    Repository repo;
    std::map<std::string, std::string> blobs = {
        { "editor-1.0.0", "editor-v1" },
        { "editor-1.1.0", "editor-v2-data" },
    };
    auto provider = [&](Manifest const& m, std::string& out) {
        auto it = blobs.find(m.name + "-" + m.version.to_string());
        if (it == blobs.end())
            return false;
        out = it->second;
        return true;
    };

    EXPECT(repo.add(make_pkg("editor", "1.0.0", blobs["editor-1.0.0"])) == Error::ok);
    PackageDb db;
    EXPECT(db.install(repo, "editor", provider) == Error::ok);

    // Downgrade/same-version rejected.
    EXPECT(db.upgrade(repo, "editor", provider) == Error::downgrade_rejected);

    // Upgrade preserves rollback history.
    EXPECT(repo.add(make_pkg("editor", "1.1.0", blobs["editor-1.1.0"])) == Error::ok);
    EXPECT(db.upgrade(repo, "editor", provider) == Error::ok);
    EXPECT(db.has_rollback("editor"));

    auto db_path = (std::filesystem::temp_directory_path() / "exile_pkg_test.db").string();
    std::filesystem::remove(db_path);
    EXPECT(db.save(db_path) == Error::ok);

    PackageDb reloaded;
    EXPECT(reloaded.load(db_path) == Error::ok);
    Manifest m;
    EXPECT(reloaded.find("editor", m));
    EXPECT(m.version == (Version { 1, 1, 0 }));
    EXPECT(reloaded.has_rollback("editor"));

    // Rollback restores 1.0.0 cleanly.
    EXPECT(reloaded.rollback("editor") == Error::ok);
    EXPECT(reloaded.find("editor", m));
    EXPECT(m.version == (Version { 1, 0, 0 }));
    EXPECT(reloaded.verify("editor", provider) == Error::ok);

    EXPECT(reloaded.remove("editor") == Error::ok);
    EXPECT(reloaded.installed().empty());
    std::filesystem::remove(db_path);
}

void test_upgrade_preserves_dependents_and_conflicts()
{
    Repository repo;
    std::map<std::string, std::string> blobs = {
        { "editor-1.0.0", "editor-v1" },
        { "editor-1.1.0", "editor-v2" },
        { "editor-1.2.0", "editor-v3" },
        { "client-1.0.0", "client" },
        { "plugin-1.0.0", "plugin" },
    };
    auto provider = [&](Manifest const& m, std::string& out) {
        auto it = blobs.find(m.name + "-" + m.version.to_string());
        if (it == blobs.end())
            return false;
        out = it->second;
        return true;
    };
    EXPECT(repo.add(make_pkg("editor", "1.0.0", blobs["editor-1.0.0"])) == Error::ok);
    EXPECT(repo.add(make_pkg("client", "1.0.0", blobs["client-1.0.0"], "editor<1.1.0")) == Error::ok);
    PackageDb db;
    EXPECT(db.install(repo, "editor", provider) == Error::ok);
    EXPECT(db.install(repo, "client", provider) == Error::ok);
    EXPECT(repo.add(make_pkg("editor", "1.1.0", blobs["editor-1.1.0"])) == Error::ok);
    EXPECT(db.upgrade(repo, "editor", provider) == Error::version_mismatch);
    EXPECT(db.remove("client") == Error::ok);
    EXPECT(repo.add(make_pkg("plugin", "1.0.0", blobs["plugin-1.0.0"])) == Error::ok);
    EXPECT(db.install(repo, "plugin", provider) == Error::ok);
    EXPECT(repo.add(make_pkg("editor", "1.2.0", blobs["editor-1.2.0"], "", "plugin")) == Error::ok);
    EXPECT(db.upgrade(repo, "editor", provider) == Error::conflict);
}
void test_rollback_preserves_installed_dependents()
{
    Repository repo;
    std::map<std::string, std::string> blobs = {
        { "core-1.0.0", "core-v1" },
        { "core-1.1.0", "core-v2" },
        { "client-1.0.0", "client" },
    };
    auto provider = [&](Manifest const& m, std::string& out) {
        auto it = blobs.find(m.name + "-" + m.version.to_string());
        if (it == blobs.end())
            return false;
        out = it->second;
        return true;
    };
    EXPECT(repo.add(make_pkg("core", "1.0.0", blobs["core-1.0.0"])) == Error::ok);
    PackageDb db;
    EXPECT(db.install(repo, "core", provider) == Error::ok);
    EXPECT(repo.add(make_pkg("core", "1.1.0", blobs["core-1.1.0"])) == Error::ok);
    EXPECT(db.upgrade(repo, "core", provider) == Error::ok);
    EXPECT(repo.add(make_pkg("client", "1.0.0", blobs["client-1.0.0"], "core>=1.1.0")) == Error::ok);
    EXPECT(db.install(repo, "client", provider) == Error::ok);
    EXPECT(db.rollback("core") == Error::version_mismatch);
}
} // namespace

int main()
{
    test_sha256_nist_vectors();
    test_manifest_validation_rejects_ambiguous_metadata();
    test_version_and_constraints();
    test_dependency_resolution_cycles_and_conflicts();
    test_upgrade_rollback_and_persistence();
    test_upgrade_preserves_dependents_and_conflicts();
    test_rollback_preserves_installed_dependents();
    std::cout << "All PackageManager tests passed.\n";
    return 0;
}
