#!/usr/bin/env python3
import argparse, os, pathlib, shutil, subprocess
r=pathlib.Path(__file__).resolve().parents[1]
p=argparse.ArgumentParser(); p.add_argument('--output',default=str(r/'build/boot')); a=p.parse_args()
base=pathlib.Path(a.output).resolve(); base.mkdir(parents=True,exist_ok=True)
qemu=os.environ.get('EUK_QEMU','qemu-system-x86_64')
grub=os.environ.get('EUK_GRUB','grub-mkrescue')
for fault,expected,code in [(None,'EUK BOOT_OK',33),('magic','EUK FAIL: boot magic',35),('cpu','EUK FAIL: CPU features',35),('map_missing','EUK FAIL: memory map missing',35),('map_truncated','EUK FAIL: memory map invalid',35),('handoff','EUK FAIL: handoff bounds',35),('map_length','EUK FAIL: memory map bounds',35),('table_dirty','EUK BOOT_OK',33),('traps','EUK: breakpoint returned',33),('irq','EUK: irq selftest ok',33),('trap_ud','EUK TRAP #UD',35),('trap_df','EUK TRAP #DF',35),('a2_nomem','EUK FAIL: early allocator init',35)]:
    case=base/(fault or 'normal'); case.mkdir(exist_ok=True)
    cmd=['python3',r/'scripts/build.py','--output',case,'--test-exit']
    if fault == 'traps':
        cmd += ['--traps']
    elif fault == 'irq':
        cmd += ['--irq']
    elif fault:
        cmd += ['--fault',fault]
    subprocess.run(cmd,check=True)
    stage=case/'iso-root'; (stage/'boot/grub').mkdir(parents=True,exist_ok=True)
    shutil.copyfile(case/'euk.elf',stage/'boot/euk.elf')
    (stage/'boot/grub/grub.cfg').write_text('set timeout=0\nset default=0\nmenuentry "EUK isolated test" {\n multiboot /boot/euk.elf\n boot\n}\n')
    subprocess.run([grub,'-o',case/'euk.iso',stage],check=True,stdout=subprocess.DEVNULL)
    for machine in (['pc','q35'] if fault in (None,'traps','irq') else ['q35']):
        cmd=[qemu,'-machine',machine,'-accel','tcg','-cpu','qemu64','-m','128M','-cdrom',str(case/'euk.iso'),'-boot','d','-display','none','-serial','stdio','-monitor','none','-no-reboot','-device','isa-debug-exit,iobase=0xf4,iosize=0x04']
        print('+',' '.join(cmd),flush=True)
        result=subprocess.run(cmd,capture_output=True,text=True,timeout=25)
        (case/f'{machine}.log').write_text(result.stdout+result.stderr)
        assert result.returncode==code, (fault,machine,result.returncode,result.stdout,result.stderr)
        assert expected in result.stdout, (fault,result.stdout)
        if code == 35: assert 'EUK BOOT_OK' not in result.stdout
        if code == 33:
            assert 'EUK: physical frame allocator ready' in result.stdout, (fault, machine, result.stdout)
        if fault == 'a2_nomem':
            assert 'EUK: physical frame allocator ready' not in result.stdout, result.stdout
        if fault == 'irq':
            for line in ('EUK: PIC remapped to 0x20','EUK: MADT','EUK: unhandled irq contained','EUK: PIC timer ok','EUK: bounded memory map parsed','EUK BOOT_OK'):
                assert line in result.stdout, (fault, machine, line, result.stdout)
            assert 'EUK TRAP #BP resumed' in result.stdout, result.stdout
            assert 'EUK: breakpoint returned' in result.stdout, result.stdout
            assert 'EUK TRAP #UD' not in result.stdout, result.stdout
            assert 'EUK TRAP #DF' not in result.stdout, result.stdout
        if fault in ('traps','irq','trap_ud','trap_df'):
            assert 'EUK: GDT/TSS/IDT loaded' in result.stdout, result.stdout
            assert 'nested trap' not in result.stdout, result.stdout
        print(f'PASS {fault or "normal"}/{machine}: exit={result.returncode}; {result.stdout.strip()}',flush=True)

# Mission D3: boot the real scheduler on bare metal. The serial log must contain
# these lines in this order; the demo exits through isa-debug-exit (33 = success).
D3_LINES = [
    'EUK D3: idle and two workers created',
    'EUK D3 T1 start',
    'EUK D3 T2 start',
    'EUK D3 T1 resumed after yield',
    'EUK D3 T2 resumed after yield',
    'EUK D3 T2 woke T1',
    'EUK D3 exit-path: self-destroy refused (still on cpu)',
    'EUK D3 T1 woken from block',
    'EUK D3 T1 sleeping 3 ticks',
    'EUK D3 idle reaped id=3 status=5',
    'EUK D3 T1 awake after sleep',
    'EUK D3 exit-path: self-destroy refused (still on cpu)',
    'EUK D3 idle reaped id=2 status=0',
    'EUK D3 stacks_in_use=1 live=1 created=3 destroyed=2',
    'EUK D3 context_switches=8',
    'EUK D3 DEMO_OK',
]
case=base/'d3_demo'; case.mkdir(exist_ok=True)
subprocess.run(['python3',r/'scripts/build.py','--output',case,'--test-exit','--demo'],check=True)
stage=case/'iso-root'; (stage/'boot/grub').mkdir(parents=True,exist_ok=True)
shutil.copyfile(case/'euk.elf',stage/'boot/euk.elf')
(stage/'boot/grub/grub.cfg').write_text('set timeout=0\nset default=0\nmenuentry "EUK D3 demo" {\n multiboot /boot/euk.elf\n boot\n}\n')
subprocess.run([grub,'-o',case/'euk.iso',stage],check=True,stdout=subprocess.DEVNULL)
for machine in ['pc','q35']:
    cmd=[qemu,'-machine',machine,'-accel','tcg','-cpu','qemu64','-m','128M','-cdrom',str(case/'euk.iso'),'-boot','d','-display','none','-serial','stdio','-monitor','none','-no-reboot','-device','isa-debug-exit,iobase=0xf4,iosize=0x04']
    print('+',' '.join(cmd),flush=True)
    result=subprocess.run(cmd,capture_output=True,text=True,timeout=40)
    (case/f'{machine}.log').write_text(result.stdout+result.stderr)
    assert result.returncode==33, ('d3_demo',machine,result.returncode,result.stdout,result.stderr)
    pos=0
    for line in D3_LINES:
        found=result.stdout.find(line,pos)
        assert found>=0, ('d3_demo missing or out of order',machine,line,result.stdout)
        pos=found+len(line)
    assert 'EUK FAIL' not in result.stdout, result.stdout
    print(f'PASS d3_demo/{machine}: exit={result.returncode}; {len(D3_LINES)} ordered serial checkpoints',flush=True)

# Mission C5: SMP boot path (build.py --smp). Real multiprocessor boot on QEMU TCG with 1, 2 and 4
# vCPUs (pc) and 2 and 4 on q35. The serial log must show AP startup, IPIs, per-CPU timers, lock
# contention, a cross-CPU TLB shootdown, FPU transparency and the multi-CPU scheduler test.
# The default (non --smp) cases above are unchanged. x2APIC is requested separately: TCG has no
# x2APIC, so the SMP image must REFUSE cleanly (exit 35, no hang) rather than run.
case=base/'smp'; case.mkdir(exist_ok=True)
subprocess.run(['python3',r/'scripts/build.py','--output',case,'--test-exit','--smp','--k4'],check=True)
stage=case/'iso-root'; (stage/'boot/grub').mkdir(parents=True,exist_ok=True)
shutil.copyfile(case/'euk.elf',stage/'boot/euk.elf')
(stage/'boot/grub/grub.cfg').write_text('set timeout=0\nset default=0\nmenuentry "EUK SMP" {\n multiboot /boot/euk.elf\n boot\n}\n')
subprocess.run([grub,'-o',case/'euk.iso',stage],check=True,stdout=subprocess.DEVNULL)
def smp_run(machine,cpus,iso,tag,log_dir):
    cmd=[qemu,'-machine',machine,'-accel','tcg','-cpu','qemu64','-smp',str(cpus),'-m','128M','-cdrom',str(iso),'-boot','d','-display','none','-serial','stdio','-monitor','none','-no-reboot','-device','isa-debug-exit,iobase=0xf4,iosize=0x04']
    print('+',' '.join(cmd),flush=True)
    result=subprocess.run(cmd,capture_output=True,text=True,timeout=120)
    (log_dir/f'{tag}.log').write_text(result.stdout+result.stderr)
    return result
for machine,cpus in [('pc',1),('pc',2),('pc',4),('q35',2),('q35',4)]:
    result=smp_run(machine,cpus,case/'euk.iso',f'{machine}-{cpus}cpu',case)
    out=result.stdout
    assert result.returncode==33, ('smp',machine,cpus,result.returncode,out,result.stderr)
    assert 'EUK FAIL' not in out, out
    aps=cpus-1
    for ap in range(1,cpus):
        assert f'EUK: SMP AP {ap} online apic={ap}' in out, (machine,cpus,ap,out)
    wanted=[
        f'EUK: SMP topology cpus={cpus} ',
        f'EUK: SMP online={cpus} of {cpus} (failed=0)',
        'EUK: SMP startup ok',
    ]
    if aps:
        wanted.append(f'EUK: SMP ipi ok bsp->ap reschedule={aps}')
    wanted += [
        'EUK: SMP call-function ok',
        f'EUK: SMP timer ok cpus={cpus}',
        'EUK: SMP lock ok total=',
    ]
    if aps:
        wanted.append('EUK: SMP tlb shootdown ok')
    wanted += [
        'EUK: SMP fpu isr-transparent ok',
        f'EUK: SMP sched ok cpus={cpus} ',
        'fpu-leaks=0 double-owner=0',
        'EUK BOOT_OK',
    ]
    pos=0
    for line in wanted:
        found=out.find(line,pos)
        assert found>=0, ('smp missing or out of order',machine,cpus,line,out)
        pos=found+len(line)
    assert 'remote-wakes=1' in out or cpus==1, out
    print(f'PASS smp/{machine}/{cpus}cpu: exit=33; AP startup, IPI, timers, locks, shootdown, FPU, scheduler',flush=True)
# x2APIC request on hardware without it: clean refusal.
case2=base/'smp_x2apic'; case2.mkdir(exist_ok=True)
subprocess.run(['python3',r/'scripts/build.py','--output',case2,'--test-exit','--smp','--smp-x2apic'],check=True)
stage=case2/'iso-root'; (stage/'boot/grub').mkdir(parents=True,exist_ok=True)
shutil.copyfile(case2/'euk.elf',stage/'boot/euk.elf')
(stage/'boot/grub/grub.cfg').write_text('set timeout=0\nset default=0\nmenuentry "EUK SMP x2apic" {\n multiboot /boot/euk.elf\n boot\n}\n')
subprocess.run([grub,'-o',case2/'euk.iso',stage],check=True,stdout=subprocess.DEVNULL)
result=smp_run('pc',2,case2/'euk.iso','x2apic-refusal',case2)
assert result.returncode==35 and 'EUK FAIL: SMP requested APIC mode unsupported' in result.stdout and 'EUK BOOT_OK' not in result.stdout, (result.returncode,result.stdout)
print('PASS smp/x2apic-unsupported: clean refusal, exit=35',flush=True)

# Mission U1: run before the separately gated F3/G3 boot cases. Require OVMF so
# missing firmware cannot be mistaken for a successful UEFI validation.
# Mission U1: required OVMF matrix
uefi_env = os.environ.copy()
uefi_env['EUK_REQUIRE_OVMF'] = '1'
subprocess.run(['python3', str(r/'scripts/uefi_test.py'), '--logs', str(base/'uefi-logs')],
               check=True, env=uefi_env)

# Mission F3: opt-in hardware-backed INACTIVE address-space self-test (build.py --vm-selftest).
# Runs the real engine on the real frame allocator and the real identity window. The serial
# log must show the stages in order, CR3 unchanged, and a final OK before the normal boot
# completes; the fault build must fail through the kernel's normal failure exit. The default
# cases above never enable this path. A host-model pass is NOT a substitute for this test.
F3_LINES = [
    'EUK: kernel heap ready',
    'EUK VM: selftest start',
    'EUK VM STAGE create-failures ok',
    'EUK VM STAGE root ok',
    'EUK VM STAGE map-4k ok',
    'EUK VM STAGE map-2m ok',
    'EUK VM STAGE unmap ok',
    'EUK VM STAGE protect ok',
    'EUK VM STAGE policy ok',
    'EUK VM STAGE owned-frames ok',
    'EUK VM STAGE teardown ok',
    'EUK VM STAGE injected-failures ok',
    'EUK VM STAGE fault-sweep ok',
    'EUK VM: CR3 unchanged',
    'EUK VM OK checks=',
    ' sweep=',
    'EUK BOOT_OK',
]
for tag,extra,code in [('vm_selftest',['--vm-selftest'],33),('vm_selftest_fault',['--vm-selftest','--vm-selftest-fault'],35)]:
    case=base/tag; case.mkdir(exist_ok=True)
    subprocess.run(['python3',r/'scripts/build.py','--output',case,'--test-exit',*extra],check=True)
    stage=case/'iso-root'; (stage/'boot/grub').mkdir(parents=True,exist_ok=True)
    shutil.copyfile(case/'euk.elf',stage/'boot/euk.elf')
    (stage/'boot/grub/grub.cfg').write_text('set timeout=0\nset default=0\nmenuentry "EUK VM selftest" {\n multiboot /boot/euk.elf\n boot\n}\n')
    subprocess.run([grub,'-o',case/'euk.iso',stage],check=True,stdout=subprocess.DEVNULL)
    for machine in ('pc','q35'):
        cmd=[qemu,'-machine',machine,'-accel','tcg','-cpu','qemu64','-m','128M','-cdrom',str(case/'euk.iso'),'-boot','d','-display','none','-serial','stdio','-monitor','none','-no-reboot','-device','isa-debug-exit,iobase=0xf4,iosize=0x04']
        print('+',' '.join(cmd),flush=True)
        result=subprocess.run(cmd,capture_output=True,text=True,timeout=60)
        (case/f'{machine}.log').write_text(result.stdout+result.stderr)
        out=result.stdout
        assert result.returncode==code, (tag,machine,result.returncode,out,result.stderr)
        if code==33:
            assert 'EUK VM FAIL' not in out and 'EUK FAIL' not in out, out
            pos=0
            for line in F3_LINES:
                found=out.find(line,pos)
                assert found>=0, ('vm selftest missing or out of order',machine,line,out)
                pos=found+len(line)
            assert 'EUK VM STAGE split' not in out, 'kernel profile must not claim the split stage'
            print(f'PASS {tag}/{machine}: exit=33; {len(F3_LINES)} ordered serial checkpoints; CR3 unchanged',flush=True)
        else:
            assert 'EUK VM FAIL: ' in out and 'EUK FAIL: vm selftest' in out, out
            assert 'EUK VM OK' not in out and 'EUK BOOT_OK' not in out, out
            print(f'PASS {tag}/{machine}: exit=35; failure reported, no success claimed',flush=True)

# G3: compile the opt-in PCI capability/binding code into the image and prove the
# ordinary boot path remains unchanged. This is a build/boot regression, not device testing.
case=base/'g3'; case.mkdir(exist_ok=True)
subprocess.run(['python3',r/'scripts/build.py','--output',case,'--test-exit','--g3'],check=True)
stage=case/'iso-root'; (stage/'boot/grub').mkdir(parents=True,exist_ok=True)
shutil.copyfile(case/'euk.elf',stage/'boot/euk.elf')
(stage/'boot/grub/grub.cfg').write_text('set timeout=0\nset default=0\nmenuentry "EUK G3 compile-only regression" {\n multiboot /boot/euk.elf\n boot\n}\n')
subprocess.run([grub,'-o',case/'euk.iso',stage],check=True,stdout=subprocess.DEVNULL)
cmd=[qemu,'-machine','q35','-accel','tcg','-cpu','qemu64','-m','128M','-cdrom',str(case/'euk.iso'),'-boot','d','-display','none','-serial','stdio','-monitor','none','-no-reboot','-device','isa-debug-exit,iobase=0xf4,iosize=0x04']
result=subprocess.run(cmd,capture_output=True,text=True,timeout=40)
(case/'q35.log').write_text(result.stdout+result.stderr)
assert result.returncode==33 and 'EUK BOOT_OK' in result.stdout and 'EUK FAIL' not in result.stdout, ('g3 boot regression',result.returncode,result.stdout,result.stderr)
print('PASS g3/q35: G3 compiled; ordinary boot path remains unchanged',flush=True)
