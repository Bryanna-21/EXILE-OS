cmake_minimum_required(VERSION 3.25)

project(ExileOS NONE)

message(STATUS "Building the native OMNI x86-64 kernel.")

add_custom_target(omni-kernel ALL
    COMMAND bash "${CMAKE_CURRENT_SOURCE_DIR}/OMNI-Kernel/build.sh"
        --out "${CMAKE_BINARY_DIR}/omni"
    BYPRODUCTS
        "${CMAKE_BINARY_DIR}/omni/kernel.elf"
        "${CMAKE_BINARY_DIR}/omni/kernel32.elf"
        "${CMAKE_BINARY_DIR}/omni/build-info.txt"
    WORKING_DIRECTORY "${CMAKE_CURRENT_SOURCE_DIR}"
    USES_TERMINAL
    VERBATIM
)

# OMNI does not yet produce an installable disk image or userland payload.
install(CODE "message(STATUS \"OMNI kernel build has no installable OS image yet\")")
