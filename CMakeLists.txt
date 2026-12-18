cmake_minimum_required(VERSION 3.25)

project(ExileOS NONE)

set(NEBULA_BUILD_ENTRY "${CMAKE_CURRENT_SOURCE_DIR}/Nebula-Kernel/build.sh")
message(STATUS "Building the Nebula Kernel through its authoritative build entry point.")

add_custom_target(nebula-kernel ALL
    COMMAND bash "${NEBULA_BUILD_ENTRY}"
        --out "${CMAKE_BINARY_DIR}/nebula"
    BYPRODUCTS
        "${CMAKE_BINARY_DIR}/nebula/kernel.elf"
        "${CMAKE_BINARY_DIR}/nebula/kernel32.elf"
        "${CMAKE_BINARY_DIR}/nebula/build-info.txt"
    WORKING_DIRECTORY "${CMAKE_CURRENT_SOURCE_DIR}"
    USES_TERMINAL
    VERBATIM
)

# The current boot candidate does not yet produce an installable disk image or userland payload.
install(CODE "message(STATUS \"Nebula Kernel has no installable OS image yet\")")
