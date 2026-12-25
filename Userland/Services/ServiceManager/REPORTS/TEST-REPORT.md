# Test report

Executed in a clean hosted build directory:

- CMake configure: passed.
- C++17 build with -Wall -Wextra -Wpedantic -Werror: passed.
- CTest service_manager_tests: passed (1/1).

Coverage includes dependency startup ordering, dependent-first shutdown, duplicate registration, cycle detection, failed startup state, rollback, missing dependencies and state snapshots.

No no_std, QEMU, ring-3, or physical-hardware tests are claimed.
