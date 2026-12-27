#include <exile/pkg/package_manager.hpp>

#include <filesystem>
#include <fstream>
#include <iostream>
#include <sstream>

using namespace exile::pkg;

namespace {

bool read_payload_file(std::string const& repo_dir, Manifest const& manifest, std::string& out)
{
    auto path = std::filesystem::path(repo_dir) / (manifest.name + "-" + manifest.version.to_string() + ".epkg");
    std::ifstream in(path, std::ios::binary);
    if (!in)
        return false;
    std::ostringstream buf;
    buf << in.rdbuf();
    out = buf.str();
    return true;
}

void usage()
{
    std::cerr << "Usage: epkg <db-path> <repo-dir> <command> [package]\n"
              << "Commands: list | plan <pkg> | install <pkg> | upgrade <pkg> | remove <pkg> | rollback <pkg> | verify <pkg>\n";
}

} // namespace

int main(int argc, char** argv)
{
    if (argc < 4) {
        usage();
        return 2;
    }
    std::string db_path = argv[1];
    std::string repo_dir = argv[2];
    std::string cmd = argv[3];

    PackageDb db;
    if (std::filesystem::exists(db_path)) {
        auto err = db.load(db_path);
        if (err != Error::ok) {
            std::cerr << "Failed to load database: " << error_name(err) << '\n';
            return 1;
        }
    }

    Repository repo;
    if (cmd != "list" && cmd != "remove" && cmd != "rollback" && cmd != "verify") {
        auto err = repo.load_directory(repo_dir);
        if (err != Error::ok) {
            std::cerr << "Failed to load repository: " << error_name(err) << '\n';
            return 1;
        }
    }

    auto provider = [&](Manifest const& m, std::string& out) {
        return read_payload_file(repo_dir, m, out);
    };

    if (cmd == "list") {
        for (auto const& m : db.installed())
            std::cout << m.name << " " << m.version.to_string() << " (" << m.arch << ")\n";
        return 0;
    }
    if (argc < 5) {
        usage();
        return 2;
    }
    std::string target = argv[4];
    Error err = Error::invalid_argument;
    if (cmd == "plan") {
        std::vector<Manifest> order;
        err = db.plan_install(repo, target, order);
        if (err == Error::ok) {
            for (auto const& m : order)
                std::cout << m.name << " " << m.version.to_string() << '\n';
            return 0;
        }
    } else if (cmd == "install") {
        err = db.install(repo, target, provider);
        if (err == Error::ok)
            err = db.save(db_path);
    } else if (cmd == "upgrade") {
        err = db.upgrade(repo, target, provider);
        if (err == Error::ok)
            err = db.save(db_path);
    } else if (cmd == "remove") {
        err = db.remove(target);
        if (err == Error::ok)
            err = db.save(db_path);
    } else if (cmd == "rollback") {
        err = db.rollback(target);
        if (err == Error::ok)
            err = db.save(db_path);
    } else if (cmd == "verify") {
        err = db.verify(target, provider);
    } else {
        usage();
        return 2;
    }

    if (err != Error::ok) {
        std::cerr << cmd << " failed: " << error_name(err) << '\n';
        return 1;
    }
    return 0;
}
