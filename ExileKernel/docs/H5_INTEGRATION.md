# H5 integration and earlier-milestone boundaries

## Opt-in build

Run `python3 ExileKernel/scripts/apply_h5.py`, then build with `python3 ExileKernel/scripts/build.py --h5`. The script adds `mod h5` under `#[cfg(euk_h5)]` and adds a `--h5` build switch. The default build does not compile or invoke H5. No H5 call is added to the boot path.

## Caller integration

A future lifecycle owner should construct H3 over the existing H2 memory owner, construct H5 with an explicit policy, call `start`, sample H3 statistics, and explicitly drive `tick` from a context that guarantees serialized access. This delivery does not wire an automatic worker into the scheduler.

## H4 and D5

H4 is not automatically invoked by H5. H4 teardown requires its existing consuming E3 handoff and explicit `--h4` gate; H5 has no safe API to initiate or bypass that handoff. D5 remains disabled because its current destruction path does not provide genuine H2 handles. H5 neither fabricates those handles nor changes H4.

## Protected paths

No H1 allocator, H2 ownership, H3 reclaimer, H4 teardown, or `Kernel/` source is changed by this overlay. The integration script modifies only `ExileKernel/src/kernel.rs` and `ExileKernel/scripts/build.py`.
