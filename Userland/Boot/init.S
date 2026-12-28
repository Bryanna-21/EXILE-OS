/* MVP PID 1 is the interactive shell itself. Split init and shell into separate
 * processes only after the canonical child-process spawn path is QEMU-green. */
.include "shell.S"
