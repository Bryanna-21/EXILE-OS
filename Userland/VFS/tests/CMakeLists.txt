cmake_minimum_required(VERSION 3.16)
project(exile_vfs_host_tests LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

find_package(Threads REQUIRED)

add_executable(vfs_tests
    "${CMAKE_CURRENT_LIST_DIR}/../src/vfs.cpp"
    "${CMAKE_CURRENT_LIST_DIR}/vfs_tests.cpp")
target_include_directories(vfs_tests PRIVATE
    "${CMAKE_CURRENT_LIST_DIR}/../include")
target_link_libraries(vfs_tests PRIVATE Threads::Threads)
target_compile_options(vfs_tests PRIVATE -Wall -Wextra -Wpedantic -Werror)

enable_testing()
add_test(NAME exile_vfs_host COMMAND vfs_tests)
