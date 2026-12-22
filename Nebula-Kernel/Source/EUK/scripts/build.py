#!/usr/bin/env python3
"""No downloads or mutable dependency resolution; supply a verified Rust sysroot."""
import argparse, os, pathlib, shutil, subprocess
ROOT = pathlib.Path(__file__).resolve().parents[1]
p = argparse.ArgumentParser()
p.add_argument('--output', default=str(ROOT / 'build'))
p.add_argument('--fault', choices=['magic','cpu','map_missing','map_truncated','handoff','map_length','table_dirty','trap_ud','trap_df','a2_nomem'])
p.add_argument('--test-exit', action='store_true')
p.add_argument('--demo', action='store_true', help='build the D3 cooperative scheduler demo (cfg euk_d3_demo)')
p.add_argument('--k2-sched', action='store_true', help='K2: opt-in PIT-driven scheduler preemption integration; implies --irq and --demo')
p.add_argument('--k2-runtime', action='store_true', help='K2: combined APIC/MMIO trap and PIT timer-driven scheduler lifecycle; opt-in')
p.add_argument('--traps', action='store_true', help='install and self-test the C2 exception subsystem')
p.add_argument('--irq', action='store_true', help='enable the C3 interrupt-controller/timer self-test (implies --traps)')
p.add_argument('--k2-trap', action='store_true', help='K2: opt-in NX/uncached mapping for standard APIC/IOAPIC/HPET MMIO windows; implies --irq')
p.add_argument('--d6', action='store_true', help='compile the D6 capability/IPC/service/driver subsystem and its D5 dependencies into the image (cfg euk_d6); nothing runs at boot')
p.add_argument('--h4', action='store_true', help='compile the opt-in H4 ownership-safe teardown integration (cfg euk_h4); never activates teardown at boot')
p.add_argument('--h5', action='store_true', help='compile the opt-in H5 bounded pressure coordinator (cfg euk_h5); no worker is scheduled at boot')
p.add_argument('--smp', action='store_true', help='C5: build the separately gated SMP boot path (cfg euk_smp, -DEUK_SMP trampoline); implies --traps. Default builds are unchanged.')
p.add_argument('--smp-x2apic', action='store_true', help='with --smp: run the SMP path in x2APIC mode (needs a CPU model with x2APIC, e.g. qemu -cpu max)')
p.add_argument('--pci', action='store_true', help='G1: run opt-in native PCI mechanism #1 discovery and E2 registration on the BSP')
p.add_argument('--g2', action='store_true', help='G2: compile PCI resource/DMA foundations and run the existing read-only PCI discovery path; no drivers or bus mastering')
p.add_argument('--g3', action='store_true', help='G3: compile PCI capability discovery and non-activating driver-binding metadata; implies G1/G2, no device activation')
p.add_argument('--i1', action='store_true', help='I1: compile the dormant device resource management layer; builds on G3 (so G1/G2 compile and discovery behave as in --g3), activates no hardware')
p.add_argument('--i2', action='store_true', help='I2: compile the dormant device interrupt-management layer; no boot-path activation or hardware programming')
p.add_argument('--j1', action='store_true', help='J1: device-bound interrupt-vector allocation; implies --i1; no hardware programming')
p.add_argument('--j2', action='store_true', help='J2: bind J1 interrupt leases to the existing IRQ handler table; implies --j1; no hardware activation')
p.add_argument('--j3', action='store_true', help='J3: compile bounded software interrupt delivery/completion; implies --j2; no hardware activation')
p.add_argument('--j4', action='store_true', help='J4: compile bounded interrupt-controller/source routing preparation; implies --j3; no hardware activation')
p.add_argument('--j5', action='store_true', help='J5: compile read-only ACPI firmware interrupt-topology normalization; implies --j4; no hardware activation')
p.add_argument('--g4', action='store_true', help='G4: compile strict ELF64 validation and process-image integration; opt-in only')
p.add_argument('--g5', action='store_true', help='G5: compile process-identity ownership and syscall security over D5; opt-in only')
p.add_argument('--k5', action='store_true', help='K5: compile fail-closed security/recovery contracts; platform crypto and durable storage remain external')
p.add_argument('--k4', action='store_true', help='K4: compile opt-in device admission, MMIO, DMA and driver-service boundary adapters over I1/G2/J4; no hardware activation')
p.add_argument('--k3', action='store_true', help='K3: compile the process/user-execution integration facade over D5/G4/B3/D6/G5; no user entry or boot activation')
p.add_argument('--k3-runtime', action='store_true', help='K3: opt-in high-half U4-backed static ELF ring-3/SYSCALL smoke runtime; requires QEMU validation')
p.add_argument('--k-service', action='store_true', help='K-SERVICE: compile D5-backed user-service launch and bounded supervision; opt-in, no default boot activation')
p.add_argument('--k6', action='store_true', help='K6: compile K2-K5 facades and fail-closed gate; no boot/runtime activation')
p.add_argument('--uefi', action='store_true', help='U1: build the opt-in UEFI-capable kernel image')
p.add_argument('--vm-selftest', action='store_true', help='F3/K2: run the opt-in E3 VM self-test. Default profile tests an inactive root; with --high-half, also tests an active E3 root and restores U2 CR3.')
p.add_argument('--vm-selftest-fault', action='store_true', help='with --vm-selftest: deliberately fail the self-test (cfg fault_vm_selftest) to exercise the failure path')
p.add_argument('--high-half', action='store_true', help='U2: build the opt-in high-half kernel image')
p.add_argument('--vm-runtime', action='store_true', help='Phase 1: compile the dormant H2-backed process VM runtime; requires --high-half')
p.add_argument('--u3', action='store_true', help='U3: run the guarded kernel-stack self-test; requires --high-half')
p.add_argument('--u4', action='store_true', help='U4: opt-in high-half trap/fault readiness; requires --high-half')
p.add_argument('--u4-probe', choices=['text_write','rodata_write','data_exec','null','gp','boot_overflow'], help='with --u4: inject a deliberate kernel fault whose cause U4 must name')
p.add_argument('--hh-fault', choices=['text_write','rodata_write','data_exec','stack_guard','u3_overflow'], help='with --high-half: inject a high-half protection fault')
a = p.parse_args()
if a.k6:
    a.k3 = True
    a.k4 = True
    a.k5 = True
a.k4_smp = getattr(a, 'k4_smp', False)
if a.k2_runtime:
    a.k2_trap = True
    a.k2_sched = True
if a.k_service:
    a.k3 = True
if a.k3_runtime:
    a.k3 = True
    a.high_half = True
    a.u3 = True
    a.u4 = True
    a.irq = True
if a.k4:
    a.g2 = True
    a.i1 = True
    a.j4 = True
    a.k4_smp = True
if a.k3_runtime and a.k4 and not a.smp:
    raise SystemExit('--k3-runtime --k4 requires --smp so the cross-CPU reclamation gate has an initialized online CPU set')
if a.k3:
    a.d6 = True
    a.g4 = True
    a.g5 = True
if a.k2_trap:
    if a.smp or a.smp_x2apic or a.uefi or a.high_half or a.vm_selftest or a.vm_selftest_fault or a.fault:
        raise SystemExit('--k2-trap is a single-BSP Multiboot mapping test and cannot combine with SMP, UEFI, high-half, VM self-test, or fault injection')
    a.irq = True
if a.k2_sched:
    if a.smp or a.smp_x2apic or a.uefi or a.high_half or a.vm_selftest or a.vm_selftest_fault or a.fault:
        raise SystemExit('--k2-sched is a single-BSP Multiboot test and cannot combine with SMP, UEFI, high-half, VM self-test, or fault injection')
    a.demo = True
    a.irq = True
if a.j5: a.j4 = True  # J5 requires J4 controller/source abstractions; firmware-only and inactive
if a.j4: a.j3 = True  # J4 requires J3/J2/J1 ownership and delivery contracts
if a.j3: a.j2 = True  # J3 requires the J2 handler binding lifecycle
if a.j2: a.j1 = True  # J2 requires J1 lease ownership and the existing IRQ table
if a.i2: a.i1 = True  # I2 builds on I1 device ownership and G3 metadata
if a.j1: a.i1 = True  # J1 requires I1 device identity and G3 vector planning
if a.i1: a.g3 = True  # I1 builds on G3 metadata (and thus G1/G2); it activates no hardware
if a.hh_fault and not a.high_half:
    raise SystemExit('--hh-fault requires --high-half')
if a.u3 and not a.high_half:
    raise SystemExit('--u3 requires --high-half')
if a.u4 and not a.high_half:
    raise SystemExit('--u4 requires --high-half')
if a.u4_probe and not a.u4:
    raise SystemExit('--u4-probe requires --u4')
if a.u4 and a.hh_fault:
    raise SystemExit('--u4 cannot be combined with --hh-fault (use --u4-probe)')
if a.hh_fault == 'u3_overflow' and not a.u3:
    raise SystemExit('--hh-fault u3_overflow requires --u3')
if a.high_half and (a.uefi or (a.smp and not (a.k3_runtime and a.k4_smp)) or a.vm_selftest_fault or a.fault or a.demo or a.traps or (a.irq and not a.k3_runtime)):
    raise SystemExit('--high-half cannot be combined with UEFI, traps, demo, Multiboot fault injection, or VM self-test fault injection; SMP is permitted only for the opt-in K3 runtime with K4 SMP reclamation enabled, and x2APIC is allowed for mapped-MMIO-independent high-half startup')
if a.uefi and (a.smp or a.demo or a.traps or a.irq or a.vm_selftest or a.fault):
    raise SystemExit('--uefi cannot be combined with SMP, demo, traps, IRQ, VM self-test, or Multiboot fault injection')
if a.vm_selftest_fault and not a.vm_selftest:
    raise SystemExit('--vm-selftest-fault requires --vm-selftest')
if a.smp_x2apic and not a.smp:
    raise SystemExit('--smp-x2apic requires --smp')
out = pathlib.Path(a.output).resolve(); out.mkdir(parents=True, exist_ok=True)
rustc = os.environ.get('EUK_RUSTC')
if not rustc:
    if os.name == 'nt' or os.environ.get('MSYSTEM'):
        try:
            rustc = subprocess.run(
                ['rustup', 'which', '--toolchain', '1.91.1-x86_64-pc-windows-gnu', 'rustc'],
                check=True, capture_output=True, text=True,
            ).stdout.strip()
        except (FileNotFoundError, subprocess.CalledProcessError):
            rustc = 'rustc'
    else:
        rustc = 'rustc'

# MSYS2 Python needs POSIX paths when launching Windows executables.
if os.environ.get('MSYSTEM') and rustc != 'rustc':
    cygpath = shutil.which('cygpath')
    if cygpath:
        rustc = subprocess.run(
            [cygpath, '-u', rustc],
            check=True, capture_output=True, text=True,
        ).stdout.strip()

version = subprocess.check_output([rustc, '--version'], text=True)
# Defaults are the pinned toolchain and target. Both can be overridden ONLY by
# explicit environment variables, and every override is announced, because a
# build made that way is not the pinned reproducible build:
#   EUK_ALLOW_UNPINNED_RUSTC=1  accept a rustc other than 1.91.1
#   EUK_TARGET=host             compile against the host target's `core` (for
#                               machines without the x86_64-unknown-none library);
#                               the image is still freestanding and static.
unpinned = os.environ.get('EUK_ALLOW_UNPINNED_RUSTC') == '1'
if not version.startswith('rustc 1.91.1 '):
    if not unpinned: raise SystemExit('Requires Rust 1.91.1 (or set EUK_ALLOW_UNPINNED_RUSTC=1 for a non-reproducible build)')
    print('WARNING: unpinned rustc:', version.strip(), '- not the verified reproducible toolchain', flush=True)
target = os.environ.get('EUK_TARGET', 'x86_64-unknown-none')
target_flags = []
if target == 'host':
    print('WARNING: EUK_TARGET=host - built against the host target libraries, not x86_64-unknown-none', flush=True)
else:
    target_flags = ['--target', target]
sysroot = os.environ.get('EUK_SYSROOT')
flags = ['--sysroot', sysroot] if sysroot else []
def run(args):
    print('+', ' '.join(str(x) for x in args), flush=True)
    env = os.environ.copy()
    if os.environ.get('MSYSTEM'):
        temp_dir = ROOT / 'build' / 'tmp'
        temp_dir.mkdir(parents=True, exist_ok=True)
        env['TMP'] = str(temp_dir)
        env['TEMP'] = str(temp_dir)
        env['TMPDIR'] = str(temp_dir)
    subprocess.run(
        [str(x) for x in args],
        check=True,
        cwd=ROOT,
        env=env,
    )
if a.k3_runtime:
    fixture_dir = ROOT / 'build'
    fixture_dir.mkdir(parents=True, exist_ok=True)
    user_object = out / 'k3-ring3-user.o'
    user_elf = fixture_dir / 'k3-ring3-user.elf'
    run([os.environ.get('EUK_NASM', 'nasm'), '-f', 'elf64',
         ROOT / 'src/k3/fixtures/ring3_smoke.S', '-o', user_object])
    run([os.environ.get('EUK_LD', 'ld'), '-nostdlib', '-static', '-z',
         'max-page-size=0x1000', '-T', ROOT / 'src/k3/fixtures/ring3_smoke.ld',
         user_object, '-o', user_elf])
traps = a.traps or a.irq or a.smp or a.u4 or a.fault in ['trap_ud','trap_df']
defs = (['-DEUK_UEFI'] if a.uefi else []) + (['-DEUK_SMP'] if a.smp else []) + (['-DEUK_HIGH_HALF'] if a.high_half else []) + (['-DEUK_K2_TRAP'] if a.k2_trap else []) + (['-DTEST_EXIT'] if a.test_exit else []) + (['-DEUK_VM_SELFTEST'] if a.vm_selftest else []) + (['-DEUK_K3_RUNTIME'] if a.k3_runtime else []) + ([f'-DFAULT_{a.fault.upper()}'] if a.fault in ['magic','cpu','table_dirty'] else [])
run([os.environ.get('EUK_CC','gcc'), '-m64','-c','-ffreestanding','-fno-pie', *defs, ROOT/'src/arch/x86_64/entry.S','-o',out/'entry.o'])
objects = [out/'entry.o']
if traps:
    run([os.environ.get('EUK_CC','gcc'), '-m64','-c','-ffreestanding','-fno-pie', ROOT/'src/arch/x86_64/exceptions.S','-o',out/'exceptions.o'])
    objects.append(out/'exceptions.o')
# Final K2 head keeps U3 opt-in; U4 implies it; J1-J5 and K2 workflows verify the opt-in graph.
if a.vm_runtime and not a.high_half:
    p.error('--vm-runtime requires --high-half')
cfg = (['--cfg','euk_uefi'] if a.uefi else []) + (['--cfg','euk_high_half'] if a.high_half else []) + (['--cfg','euk_vm_runtime'] if a.vm_runtime else []) + (['--cfg','euk_k2_trap'] if a.k2_trap else []) + (['--cfg','euk_u3'] if (a.u3 or a.u4) else []) + (['--cfg','euk_u4'] if a.u4 else []) + (['--cfg',f'euk_u4_probe_{a.u4_probe}'] if a.u4_probe else []) + (['--cfg',f'euk_hh_fault_{a.hh_fault}'] if a.hh_fault else []) + (['--cfg','euk_pci'] if (a.pci or a.g2 or a.g3) else []) + (['--cfg','euk_g2'] if (a.g2 or a.g3) else []) + (['--cfg','euk_g3'] if a.g3 else []) + (['--cfg','euk_i1'] if a.i1 else []) + (['--cfg','euk_i2'] if a.i2 else []) + (['--cfg','euk_j1'] if a.j1 else []) + (['--cfg','euk_j2'] if a.j2 else []) + (['--cfg','euk_j3'] if a.j3 else []) + (['--cfg','euk_j4'] if a.j4 else []) + (['--cfg','euk_j5'] if a.j5 else []) + (['--cfg','euk_g4'] if a.g4 else []) + (['--cfg','euk_g5'] if a.g5 else []) + (['--cfg','euk_k5'] if a.k5 else []) + (['--cfg','euk_k6'] if a.k6 else []) + (['--cfg','euk_k3_runtime'] if a.k3_runtime else []) + (['--cfg','euk_k4'] if a.k4 else []) + (['--cfg','euk_k4_smp'] if a.k4_smp else []) + (['--cfg','euk_k3'] if a.k3 else []) + (['--cfg','euk_k_service'] if a.k_service else []) + (['--cfg','test_exit'] if a.test_exit else []) + (['--cfg','euk_d3_demo'] if a.demo else []) + (['--cfg','euk_k2_sched'] if a.k2_sched else []) + (['--cfg','euk_host_mem'] if target == 'host' else []) + (['--cfg','euk_traps'] if traps else []) + (['--cfg','euk_irq'] if a.irq else []) + (['--cfg','euk_d6'] if a.d6 else []) + (['--cfg','euk_h5'] if a.h5 else []) + (['--cfg','euk_smp'] if a.smp else []) + (['--cfg','euk_smp_x2apic'] if a.smp_x2apic else []) + (['--cfg','euk_vm_selftest'] if a.vm_selftest else []) + (['--cfg','fault_vm_selftest'] if a.vm_selftest_fault else []) + (['--cfg',f'fault_{a.fault}'] if a.fault in ['map_missing','map_truncated','handoff','map_length','trap_ud','trap_df','a2_nomem'] else [])
run([rustc, *flags, '--edition=2024',*target_flags,'--crate-type','staticlib','-C','panic=abort','-C','opt-level=2','-C','relocation-model=static', *(['-C','code-model=kernel'] if a.high_half else []), '-C','no-redzone=yes','-C','debuginfo=0','--remap-path-prefix',f'{ROOT}=EUK', *cfg, ROOT/'src/kernel.rs','-o',out/'kernel.a'])
run([os.environ.get('EUK_LD','ld'), '-nostdlib','--gc-sections','--build-id=none','-z','max-page-size=0x1000','-T',ROOT/('src/arch/x86_64/linker_uefi.ld' if a.uefi else ('src/arch/x86_64/linker_high.ld' if a.high_half else 'src/arch/x86_64/linker.ld')),*objects,out/'kernel.a','-o',out/'euk.elf'])
run(['python3',ROOT/'scripts/check.py',out/'euk.elf'])
