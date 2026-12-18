cmake_minimum_required(VERSION 3.25)

project(ExileOS NONE)

set(NEBULA_OMNI_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/Nebula-Kernel/Source/OMNI")
message(STATUS "Building the Nebula Kernel from the staged OMNI x86-64 integration path.")

add_custom_target(omni-kernel ALL
    COMMAND bash "${NEBULA_OMNI_ROOT}/build.sh"
        --out "${CMAKE_BINARY_DIR}/omni"
    BYPRODUCTS
        "${CMAKE_BINARY_DIR}/omni/kernel.elf"
        "${CMAKE_BINARY_DIR}/omni/kernel32.elf"
        "${CMAKE_BINARY_DIR}/omni/build-info.txt"
    WORKING_DIRECTORY "${CMAKE_CURRENT_SOURCE_DIR}"
    USES_TERMINAL
    VERBATIM
)

# The staged OMNI runtime does not yet produce an installable disk image or userland payload.
install(CODE "message(STATUS \"Nebula Kernel has no installable OS image yet\")")
