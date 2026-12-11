# J1 Build and Validation

Run from repository root:

```sh
python3 ExileKernel/scripts/audit_j1.py
python3 ExileKernel/scripts/test_i1.py
python3 ExileKernel/scripts/test_j1.py
python3 ExileKernel/scripts/test_i1_integration.py
python3 ExileKernel/scripts/test_j1_integration.py
python3 ExileKernel/scripts/build.py
python3 ExileKernel/scripts/build.py --j1
```

The repository pins Rust 1.91.1 and `x86_64-unknown-none`. `--j1` is opt-in and
implies `--i1`. Host tests compile production G1/G2/G3/I1/J1 modules through the
existing I1 harness. Host compilation is not evidence of QEMU, SMP, or hardware
interrupt behavior.
