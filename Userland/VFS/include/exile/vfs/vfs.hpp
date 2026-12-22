// SPDX-License-Identifier: Apache-2.0
#pragma once
#include <cstddef>
#include <cstdint>
#include <functional>
#include <map>
#include <memory>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>
#include <vector>

namespace exile::vfs {
constexpr std::size_t path_max = 4096;
constexpr std::size_t component_max = 255;
constexpr std::size_t descriptor_limit = 256;

enum class Error { ok, invalid_argument, invalid_path, name_too_long, path_too_long, not_found, exists, not_directory, is_directory, not_empty, permission_denied, read_only, invalid_handle, stale_handle, bad_access, unsupported, no_space, busy, io, loop };
enum class NodeType { regular, directory, symlink, device };
enum class Access { read_only, write_only, read_write, execute };
enum class SeekWhence { begin, current, end };
struct FilesystemCapabilities { bool read{true}; bool write{true}; bool create{true}; bool remove{true}; bool rename{true}; bool enumerate{true}; bool truncate{true}; bool symlinks{false}; bool persistent{false}; bool block_backed{false}; };
struct Metadata { NodeType type{}; std::uint64_t size{}; std::uint32_t mode{}; std::uint32_t uid{}; std::uint32_t gid{}; std::uint64_t inode{}; };
struct DirEntry { std::string name; Metadata metadata; };
struct MountOptions { bool read_only{false}; bool no_exec{false}; bool no_suid{true}; };
struct Credentials { std::uint32_t uid{0}; std::uint32_t gid{0}; bool privileged{false}; };
struct OpenOptions { Access access{Access::read_only}; bool create{false}; bool exclusive{false}; bool truncate{false}; bool append{false}; std::uint32_t mode{0644}; };
struct Handle { std::uint32_t slot{}; std::uint32_t generation{}; };

class Filesystem {
public:
    virtual ~Filesystem() = default;
    virtual std::string_view type() const noexcept = 0;
    virtual bool supports(NodeType type) const noexcept = 0;
    virtual FilesystemCapabilities capabilities() const noexcept = 0;
    virtual Error create(std::string_view path, NodeType type, std::uint32_t mode, const Credentials&) = 0;
    virtual Error remove(std::string_view path, bool directory, const Credentials&) = 0;
    virtual Error stat(std::string_view path, Metadata&, const Credentials&) = 0;
    virtual Error check_access(std::string_view path, Access, const Credentials&) = 0;
    virtual Error read(std::string_view path, std::uint64_t offset, void* out, std::size_t length, std::size_t& done, const Credentials&) = 0;
    virtual Error write(std::string_view path, std::uint64_t offset, const void* data, std::size_t length, std::size_t& done, const Credentials&) = 0;
    virtual Error truncate(std::string_view path, std::uint64_t size, const Credentials&) = 0;
    virtual Error rename(std::string_view from, std::string_view to, const Credentials&) = 0;
    virtual Error enumerate(std::string_view path, std::vector<DirEntry>& out, const Credentials&) = 0;
};

class MemoryFilesystem final : public Filesystem {
public:
    explicit MemoryFilesystem(std::size_t byte_limit = 4 * 1024 * 1024, std::size_t node_limit = 65536);
    std::string_view type() const noexcept override { return "exile-memfs"; }
    bool supports(NodeType type) const noexcept override { return type != NodeType::device && type != NodeType::symlink; }
    FilesystemCapabilities capabilities() const noexcept override { return {}; }
    Error create(std::string_view, NodeType, std::uint32_t, const Credentials&) override;
    Error remove(std::string_view, bool, const Credentials&) override;
    Error stat(std::string_view, Metadata&, const Credentials&) override;
    Error check_access(std::string_view, Access, const Credentials&) override;
    Error read(std::string_view, std::uint64_t, void*, std::size_t, std::size_t&, const Credentials&) override;
    Error write(std::string_view, std::uint64_t, const void*, std::size_t, std::size_t&, const Credentials&) override;
    Error truncate(std::string_view, std::uint64_t, const Credentials&) override;
    Error rename(std::string_view, std::string_view, const Credentials&) override;
    Error enumerate(std::string_view, std::vector<DirEntry>&, const Credentials&) override;
private:
    struct Node { Metadata meta; std::vector<std::uint8_t> data; };
    Error check_permissions(const Node&, const Credentials&, unsigned requested) const;
    std::map<std::string, Node, std::less<>> nodes_;
    std::size_t byte_limit_, node_limit_, used_{0};
    std::uint64_t next_inode_{2};
    mutable std::mutex mutex_;
};

class Vfs {
public:
    Error register_type(std::string type, std::function<std::shared_ptr<Filesystem>()> factory);
    // Registers a type for explicitly supplied instances; mount_new is unavailable.
    Error register_type(std::string type);
    Error mount(std::string_view target, std::string_view type, std::shared_ptr<Filesystem> fs, MountOptions, const Credentials&);
    Error mount_new(std::string_view target, std::string_view type, MountOptions, const Credentials&);
    Error unmount(std::string_view target, const Credentials&);
    Error set_cwd(std::string_view path, const Credentials&);
    std::string cwd() const;
    Error open(std::string_view path, OpenOptions, const Credentials&, Handle&);
    Error close(Handle);
    Error read(Handle, void*, std::size_t, std::size_t&);
    Error write(Handle, const void*, std::size_t, std::size_t&);
    Error seek(Handle, std::int64_t, SeekWhence, std::uint64_t&);
    Error stat(std::string_view path, Metadata&, const Credentials&);
    Error mkdir(std::string_view path, std::uint32_t mode, const Credentials&);
    Error unlink(std::string_view path, const Credentials&);
    Error rmdir(std::string_view path, const Credentials&);
    Error rename(std::string_view from, std::string_view to, const Credentials&);
    Error truncate(std::string_view path, std::uint64_t size, const Credentials&);
    Error enumerate(std::string_view path, std::vector<DirEntry>&, const Credentials&);
    Error filesystem_capabilities(std::string_view path, FilesystemCapabilities&, const Credentials&) const;
    Error duplicate(Handle, Handle&);
    void close_all();
    static Error normalize(std::string_view input, std::string_view cwd, std::string& output);
private:
    struct Mount { std::string path; std::string type; std::shared_ptr<Filesystem> fs; MountOptions options; };
    struct OpenFile { std::shared_ptr<Filesystem> fs; std::string path; Access access; Credentials credentials; std::uint64_t offset{}; bool append{}; bool read_only_mount{}; };
    struct Slot { std::shared_ptr<OpenFile> file; std::uint32_t generation{1}; };
    Error normalize_current(std::string_view path, std::string& output) const;
    Error resolve(std::string_view path, const Credentials&, std::shared_ptr<Filesystem>&, std::string&, bool& read_only) const;
    Error get(Handle, OpenFile*&);
    Error get(Handle, const OpenFile*& ) const;
    mutable std::mutex mutex_;
    std::map<std::string, std::function<std::shared_ptr<Filesystem>()>, std::less<>> types_;
    std::map<std::string, Mount, std::less<>> mounts_;
    std::vector<Slot> descriptors_;
    std::string cwd_{"/"};
};
const char* error_name(Error) noexcept;
} // namespace exile::vfs
