#pragma once

#include <array>
#include <cstddef>
#include <cstdint>
#include <string>

namespace exile::pkg {

using Sha256Digest = std::array<uint8_t, 32>;

Sha256Digest sha256(uint8_t const* data, size_t len) noexcept;
Sha256Digest sha256_bytes(std::string const& bytes) noexcept;
std::string sha256_hex(Sha256Digest const& digest);
std::string sha256_hex(uint8_t const* data, size_t len);
bool is_valid_sha256_hex(std::string const& value) noexcept;

} // namespace exile::pkg
