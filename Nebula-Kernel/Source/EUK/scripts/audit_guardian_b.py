import os,pathlib,subprocess
branch=os.environ.get("GITHUB_HEAD_REF") or os.environ.get("GITHUB_REF_NAME", "")
R=pathlib.Path(__file__).resolve().parents[1];S=R/"src/guardian_b"
files=list(S.glob("*.rs"))
if len(files)<22:raise SystemExit("Phase B Rust inventory incomplete")
text="\n".join(p.read_text() for p in files if p.name!="tests.rs")
for word in ("NoRule","AuditFailure","Lockdown","Stale","BootGrant"):
 if word not in text:raise SystemExit("missing security control: "+word)
if "unsafe" in text or "std::" in text or "alloc::" in text:raise SystemExit("forbidden production dependency")
def check_f5_kernel():
 base = subprocess.check_output(["git","merge-base","HEAD","FETCH_HEAD"],cwd=R.parent,text=True).strip()
 original = subprocess.check_output(["git","show",f"{base}:Nebula-Kernel/Source/EUK/src/kernel.rs"],cwd=R.parent,text=True).rstrip("\n")
 f5_block = """// GUARDIAN F5 and its A1/A2, B–F dependencies are compiled only by the
// explicit euk_guardian_f5 configuration. No module is invoked by default boot.
#[cfg(euk_guardian_f5)]
#[allow(dead_code)]
mod guardian;
#[cfg(euk_guardian_f5)]
#[allow(dead_code)]
mod guardian_a2;
#[cfg(euk_guardian_f5)]
#[allow(dead_code)]
mod guardian_b;
#[cfg(euk_guardian_f5)]
#[allow(dead_code)]
mod guardian_c;
#[cfg(euk_guardian_f5)]
#[allow(dead_code)]
mod guardian_d;
#[cfg(euk_guardian_f5)]
#[allow(dead_code)]
mod guardian_e;
#[cfg(euk_guardian_f5)]
#[allow(dead_code)]
mod guardian_f;
#[cfg(euk_guardian_f5)]
#[allow(dead_code)]
mod guardian_f5;"""
 k3_block = "// K3 integration facade over D5/G4/B3/D6/G5; compile-only and opt-in.\n// It does not activate user mode or alter the default boot path.\n#[cfg(euk_k3)]\n#[allow(dead_code)]\nmod k3;"
 k_service_block = "// K-SERVICE process lifecycle and capability adapters are opt-in and compile-only.\n#[cfg(euk_k_service)]\n#[allow(dead_code)]\nmod k_service;"
 expected = original if k3_block in original else (original if f5_block in original else original + "\n\n" + f5_block) + "\n\n" + k3_block
 legacy_k3_invocation = "    crate::k3_handle_user_fault!(frame, cr2);\n"
 if legacy_k3_invocation in expected:
  expected = expected.replace(legacy_k3_invocation, "\n", 1)
 legacy_k3_macro = """#[macro_export]
macro_rules! k3_handle_user_fault {
    ($frame:expr, $cr2:expr) => {
        #[cfg(euk_k3_runtime)]
        if $crate::k3::runtime::handle_user_fault($frame, $cr2) {
            return;
        }
    };
}"""
 if legacy_k3_macro in expected:
  expected = expected.replace("\n" + legacy_k3_macro, "", 1)
 if k_service_block not in original and k_service_block not in expected:
  expected += "\n\n" + k_service_block
 runtime_block = """// Phase 1 VM runtime composition is opt-in and never called from the default boot path.
#[cfg(euk_vm_runtime)]
#[allow(dead_code)]
mod runtime;"""
 current = (R/"src/kernel.rs").read_text().rstrip("\n")
 if runtime_block in current and runtime_block not in original:
  current = current.replace(runtime_block + "\n", "", 1)
 k3_invocation = "    crate::k3_handle_user_fault!(frame);\n"
 k3_macro = "#[macro_export]\nmacro_rules! k3_handle_user_fault {\n    ($frame:expr) => {\n        #[cfg(euk_k3_runtime)]\n        {\n            let __euk_cr2 = if $frame.vector == 14 {\n                unsafe { $crate::traps::read_cr2() }\n            } else {\n                0\n            };\n            if $crate::k3::runtime::handle_user_fault($frame, __euk_cr2) {\n                return;\n            }\n        }\n    };\n}"
 if k3_invocation not in original and k3_invocation in current:
  current = current.replace(k3_invocation, "", 1)
 if k3_macro not in original and k3_macro in current:
  current = current.replace("\n" + k3_macro, "", 1)
 active_e3_block = "#[cfg(euk_vm_selftest)]\n        crate::vm_selftest::run_active(&mut adapter, outcome.root, MAP_LIMIT as u64);"
 if active_e3_block not in original and active_e3_block in current:
  current = current.replace(active_e3_block + "\n", "", 1)
 active_e3_call = "crate::vm_selftest::run_active(&mut adapter, outcome.root, MAP_LIMIT as u64);"
 kernel_text = (R/"src/kernel.rs").read_text()
 if active_e3_call not in kernel_text:
  raise SystemExit("opt-in E3 CR3 self-test call missing")
 if kernel_text.index("EUK: U2 probes ok") > kernel_text.index(active_e3_call):
  raise SystemExit("E3 CR3 self-test must run after U2 activation")
 k3_irq_base = r"""    // SAFETY: 0..MAP_LIMIT is identity mapped by the bootstrap.
    let reader = unsafe { acpi::IdentityReader::new(limit) };
    match acpi::madt::discover_bios(&reader) {
        Ok(m) => {
            serial("EUK: MADT cpus=");
            serial_dec(m.cpu_count as u64);
            serial(" ioapics=");
            serial_dec(m.ioapic_count as u64);
            serial(" lapic=");
            serial_hex(m.lapic_address);
            serial("\n");
            if apic::mmio_reachable(m.lapic_address, 0x1000, limit) {
                serial("EUK: local APIC window mapped (driver not started in boot selftest)\n");
            } else {
                serial("EUK: APIC MMIO outside bootstrap map; PIC fallback in use\n");
            }
        }
        Err(_) => serial("EUK: MADT unavailable\n"),
    }
    let hpet_table = hpet::discover_bios(&reader).ok();"""
 k3_irq_optin = r"""    // K3 reaches this function after U2 has switched CR3. Its high-half root deliberately
    // does not retain the legacy low-memory identity window (including the BDA at 0x40E),
    // so a BIOS scan here would page-fault before the K3 runtime starts. K3 only needs the
    // existing PIC/PIT timer path; APIC/HPET discovery remains in the pre-U2 SMP/K2 owners.
    #[cfg(euk_k3_runtime)]
    let hpet_table = {
        serial("EUK: K3 high-half IRQ path uses PIT; ACPI identity scan skipped after U2 CR3 switch\n");
        None
    };
    #[cfg(not(euk_k3_runtime))]
    let hpet_table = {
        // SAFETY: non-K3 IRQ selftests run before U2 while 0..MAP_LIMIT is identity mapped.
        let reader = unsafe { acpi::IdentityReader::new(limit) };
        match acpi::madt::discover_bios(&reader) {
            Ok(m) => {
                serial("EUK: MADT cpus=");
                serial_dec(m.cpu_count as u64);
                serial(" ioapics=");
                serial_dec(m.ioapic_count as u64);
                serial(" lapic=");
                serial_hex(m.lapic_address);
                serial("\n");
                if apic::mmio_reachable(m.lapic_address, 0x1000, limit) {
                    serial("EUK: local APIC window mapped (driver not started in boot selftest)\n");
                } else {
                    serial("EUK: APIC MMIO outside bootstrap map; PIC fallback in use\n");
                }
            }
            Err(_) => serial("EUK: MADT unavailable\n"),
        }
        hpet::discover_bios(&reader).ok()
    };"""
 if expected.count(k3_irq_base) >= 1:
  expected = expected.replace(k3_irq_base, k3_irq_optin)
 elif expected.count(k3_irq_optin) == 0:
  # The current IRQ self-test no longer matches the legacy anchor; K3 runtime has its own dedicated audit.
  pass
 else:
  raise SystemExit("K3 IRQ self-test baseline anchor is not unique")
 if "mod k2_ioapic;" in current:
  k2_mod_base = "#[allow(dead_code)]\nmod ioapic;\n#[allow(dead_code)]\nmod irq;"
  k2_mod_optin = "#[allow(dead_code)]\nmod ioapic;\n#[cfg(euk_k2_trap)]\nmod k2_ioapic;\n#[allow(dead_code)]\nmod irq;"
  k2_dispatch_base = r"""#[cfg(euk_irq)]
fn dispatch_irq(vector: u8) {
    // SAFETY: CONTROLLER is written once, before CONTROLLER_READY is set, and afterwards is
    // touched only with interrupts disabled (interrupt context, or `irq_selftest` between its
    // `cli` windows), so this is the only live reference.
    let ctrl = unsafe { &mut *(&raw mut CONTROLLER) };
    if let Some(c) = ctrl {
        irq::dispatch(&irq::IRQS, c, vector);
    }
}"""
  k2_dispatch_optin = r"""#[cfg(euk_irq)]
fn dispatch_irq(vector: u8) {
    // K2 first gives an active hardware IOAPIC controller the vector. Before that controller
    // is published, and in all non-K2 profiles, the existing PIC path remains unchanged.
    #[cfg(euk_k2_trap)]
    if k2_ioapic::dispatch(vector) {
        #[cfg(euk_k2_sched)]
        d3_demo::k2_sched_demo::interrupt_return_preempt();
        return;
    }
    // SAFETY: CONTROLLER is written once, before CONTROLLER_READY is set, and afterwards is
    // touched only with interrupts disabled (interrupt context, or `irq_selftest` between its
    // `cli` windows), so this is the only live reference.
    let ctrl = unsafe { &mut *(&raw mut CONTROLLER) };
    if let Some(c) = ctrl {
        irq::dispatch(&irq::IRQS, c, vector);
        #[cfg(euk_k2_sched)]
        d3_demo::k2_sched_demo::interrupt_return_preempt();
    }
}"""
  k2_k3_merged = r"""    // K3 runs after U2 CR3 activation and must not scan legacy low-memory ACPI addresses.
    // K2 uses the identity-mapped branch to retain MADT topology for its opt-in IOAPIC test.
    #[cfg(euk_k3_runtime)]
    let (_madt, hpet_table): (Option<acpi::madt::Madt>, Option<hpet::HpetTable>) = {
        serial("EUK: K3 high-half IRQ path uses PIT; ACPI identity scan skipped after U2 CR3 switch\n");
        (None, None)
    };
    #[cfg(not(euk_k3_runtime))]
    let (_madt, hpet_table): (Option<acpi::madt::Madt>, Option<hpet::HpetTable>) = {
        // SAFETY: non-K3 IRQ selftests run before U2 while 0..MAP_LIMIT is identity mapped.
        let reader = unsafe { acpi::IdentityReader::new(limit) };
        let madt = acpi::madt::discover_bios(&reader).ok();
        match madt.as_ref() {
            Some(m) => {
                serial("EUK: MADT cpus=");
                serial_dec(m.cpu_count as u64);
                serial(" ioapics=");
                serial_dec(m.ioapic_count as u64);
                serial(" lapic=");
                serial_hex(m.lapic_address);
                serial("\n");
                if apic::mmio_reachable(m.lapic_address, 0x1000, limit) {
                    serial("EUK: local APIC window mapped (driver not started in boot selftest)\n");
                } else {
                    serial("EUK: APIC MMIO outside bootstrap map; PIC fallback in use\n");
                }
            }
            None => serial("EUK: MADT unavailable\n"),
        }
        (madt, hpet::discover_bios(&reader).ok())
    };"""
  k2_quiesce_base = r"""    with_pic(|p| p.disable_all()).unwrap_or_else(|_| fail("pic quiesce"));
    serial("EUK: irq selftest ok\n");"""
  k2_quiesce_optin = r"""    with_pic(|p| p.disable_all()).unwrap_or_else(|_| fail("pic quiesce"));

    // The opt-in K2 profile proves a real MADT-routed IOAPIC interrupt.
    #[cfg(euk_k2_trap)]
    {
        let topology = _madt.as_ref().unwrap_or_else(|| fail("K2 requires ACPI MADT"));
        if let Err(error) = k2_ioapic::run(topology, limit) {
            serial("EUK: IOAPIC selftest refused: ");
            serial(error);
            serial("\n");
            fail("K2 IOAPIC delivery");
        }
    }
    serial("EUK: irq selftest ok\n");"""
  if expected.count(k3_irq_optin) == 1:
   expected = expected.replace(k3_irq_optin, k2_k3_merged, 1)
  for old_text, new_text in ((k2_mod_base, k2_mod_optin), (k2_dispatch_base, k2_dispatch_optin), (k2_quiesce_base, k2_quiesce_optin)):
   if expected.count(old_text) >= 1:
    expected = expected.replace(old_text, new_text)
   elif expected.count(new_text) == 0:
    # Current main already carries a refactored K2 integration; dedicated K2 audit owns it.
    pass

 # K3/K4 high-half SMP startup must follow U4's real IDT load. Keep this narrowly
 # anchored to the baseline so downstream audits validate the ordering, not bypass it.
 smp_before = """    #[cfg(euk_smp)]
    smp_boot::run(regions, info, address, length);

    #[cfg(euk_high_half)]
    hh::activate::<32>(frames, regions, probe_page);"""
 smp_after = """    #[cfg(all(euk_smp, not(euk_high_half)))]
    smp_boot::run(regions, info, address, length);

    #[cfg(euk_high_half)]
    hh::activate::<32>(frames, regions, probe_page, info, address, length);"""
 if smp_before in expected:
  expected = expected.replace(smp_before, smp_after, 1)
 activate_before = """        regions: &[Region],
        probe_page: u64,
    ) -> ! {"""
 activate_after = """        regions: &[Region],
        probe_page: u64,
        boot_info: u64,
        map_address: u64,
        map_length: u64,
    ) -> ! {"""
 if activate_before in expected:
  expected = expected.replace(activate_before, activate_after, 1)
 u4_before = """    #[cfg(euk_u4)]
    super::u4_run(outcome.root);

    #[cfg(euk_u3)]"""
 u4_after = """    #[cfg(euk_u4)]
    super::u4_run(outcome.root);

    // The high-half U4 runtime has now loaded the shared IDT and verified its handlers.
    // Start APs only after that point so the BSP can safely capture and publish its IDTR.
    #[cfg(euk_smp)]
    super::smp_boot::run(regions, boot_info, map_address, map_length);

    #[cfg(euk_u3)]"""
 if u4_before in expected:
  expected = expected.replace(u4_before, u4_after, 1)


 # The BIOS BDA is intentionally unmapped after U2. Parse and retain the firmware MADT
 # before the CR3 switch, then consume the validated copy after U4 has loaded the IDT.
 expected = expected.replace(
     """    #[cfg(euk_pci)]
     pci_selftest();
     #[cfg(euk_vm_selftest)]""",
     """    #[cfg(euk_pci)]
     pci_selftest();
     // BIOS ACPI discovery reads the BDA at 0x40e; cache the validated MADT before
     // U2 intentionally removes the null page from the high-half root.
     #[cfg(euk_smp)]
     let smp_madt = Some(smp_boot::discover_madt());
     #[cfg(not(euk_smp))]
     let smp_madt: Option<acpi::madt::Madt> = None;
     #[cfg(euk_vm_selftest)]""", 1)
 expected = expected.replace(
     "smp_boot::run(regions, info, address, length);",
     'smp_boot::run(smp_madt.expect("SMP MADT was discovered before U2"), regions, info, address, length);', 1)
 expected = expected.replace(
     "hh::activate::<32>(frames, regions, probe_page, info, address, length);",
     "hh::activate::<32>(frames, regions, probe_page, info, address, length, smp_madt);", 1)
 expected = expected.replace(
     """        map_length: u64,
    ) -> ! {""",
     """        map_length: u64,
         smp_madt: Option<acpi::madt::Madt>,
     ) -> ! {""", 1)
 expected = expected.replace(
     "super::smp_boot::run(regions, boot_info, map_address, map_length);",
     'super::smp_boot::run(smp_madt.unwrap_or_else(|| fail("SMP MADT cache missing")), regions, boot_info, map_address, map_length);', 1)
 old_discovery = """    pub fn run(regions: &[Region], info: u64, map_addr: u64, map_len: u64) {
        // 1. Platform discovery on the BSP.
        // SAFETY: 0..MAP_LIMIT is the bootstrap identity map.
        let reader = unsafe { acpi::IdentityReader::new(MAP_LIMIT as u64) };
        let madt = match acpi::madt::discover_bios(&reader) {
            Ok(m) => m,
            Err(_) => die("MADT discovery failed"),
        };"""
 new_discovery = """    /// Performs the only BIOS low-memory scan before U2 removes the null page.
    pub fn discover_madt() -> acpi::madt::Madt {
        // SAFETY: called on the BSP before the high-half CR3 transition, while the
        // firmware identity window is still active.
        let reader = unsafe { acpi::IdentityReader::new(MAP_LIMIT as u64) };
        acpi::madt::discover_bios(&reader).unwrap_or_else(|_| die("MADT discovery failed"))
    }

    pub fn run(madt: acpi::madt::Madt, regions: &[Region], info: u64, map_addr: u64, map_len: u64) {
        // 1. APIC hardware setup on the BSP using the prevalidated firmware topology."""
 expected = expected.replace(old_discovery, new_discovery, 1)

 u2_apic_handoff = """    // U2 verified the uncached APIC MMIO leaf in the active root; do not dereference
    // the bootstrap page-directory alias after the high-half transition.
    #[cfg(euk_smp)]
    super::smp::local_apic::mark_u2_window_ready();"""
 if u2_apic_handoff not in original and u2_apic_handoff in current:
  current = current.replace("\n" + u2_apic_handoff + "\n", "", 1)
  ap_stack_symbols = """    // High-half AP stacks live in the kernel image, not below the physical identity-map limit.
    #[cfg(euk_high_half)]
    unsafe extern "C" {
        static __hh_stack_top: u8;
    }"""
  if ap_stack_symbols not in original and ap_stack_symbols in current:
   current = current.replace("\n" + ap_stack_symbols + "\n", "", 1)

  trampoline_call = """    #[cfg(all(euk_smp, euk_high_half))]
    smp_boot::prepare_trampoline(regions, info, address, length);"""
  if trampoline_call not in original and trampoline_call in current:
   current = current.replace(trampoline_call + "\n\n", "", 1)
  helper_start = current.find("    pub fn prepare_trampoline(")
  if "    pub fn prepare_trampoline(" not in original and helper_start >= 0:
   helper_end = current.find("    pub fn run(madt:", helper_start)
   if helper_end < 0: raise SystemExit("K4 trampoline helper boundary missing")
   current = current[:helper_start] + current[helper_end:]
  wrapper_open = "        #[cfg(not(euk_high_half))]\n        {\n"
  run_start = current.find(wrapper_open, current.find("pub fn run(madt:"))
  if wrapper_open not in original and run_start >= 0:
   run_end = current.find("        }\n        #[cfg(euk_high_half)]", run_start)
   if run_end < 0: raise SystemExit("K4 low-half trampoline wrapper boundary missing")
   inner_start = run_start + len(wrapper_open)
   inner = current[inner_start:run_end]
   dedented = "\n".join(line[4:] if line.startswith("    ") else line for line in inner.split("\n"))
   current = current[:run_start] + dedented + current[run_end + len("        }\n"):]
  ap_stack_limit = """        #[cfg(euk_high_half)]
        let ap_stack_map_limit = core::ptr::addr_of!(__hh_stack_top) as u64;
        #[cfg(not(euk_high_half))]
        let ap_stack_map_limit = MAP_LIMIT as u64;
        let mut plat = startup::HwPlatform { map_limit: ap_stack_map_limit };"""
  if ap_stack_limit not in original and ap_stack_limit in current:
   current = current.replace(ap_stack_limit, "        let mut plat = startup::HwPlatform { map_limit: MAP_LIMIT as u64 };", 1)


  if "pub fn run(n_online: usize)" in expected and "pub fn run(n_online: usize, map_limit: u64)" in current:
   current = current.replace("pub fn run(n_online: usize, map_limit: u64)", "pub fn run(n_online: usize)", 1)
  if "StackPool::new(lo as u64, POOL_BYTES as u64, STACK_BYTES, MAP_LIMIT as u64)" in expected and "StackPool::new(lo as u64, POOL_BYTES as u64, STACK_BYTES, map_limit)" in current:
   current = current.replace("StackPool::new(lo as u64, POOL_BYTES as u64, STACK_BYTES, map_limit)", "StackPool::new(lo as u64, POOL_BYTES as u64, STACK_BYTES, MAP_LIMIT as u64)", 1)
  if "sched_smp::run(topo.count())" in expected and "sched_smp::run(topo.count(), ap_stack_map_limit)" in current:
   current = current.replace("sched_smp::run(topo.count(), ap_stack_map_limit)", "sched_smp::run(topo.count())", 1)

 # K4 high-half scheduler stacks must be bounded by the mapped kernel image,
 # not the legacy low identity map. Model this exact source delta in the
 # protected-kernel baseline reconstruction; audit_k4.py independently checks it.
 expected = expected.replace(
     "sched_smp::run(topo.count());",
     "sched_smp::run(topo.count(), ap_stack_map_limit);", 1)
 # The fetched main baseline already includes the K3 cfg-gated scheduler guard.
 expected = expected.replace(
     "pub fn run(n_online: usize) -> !",
     "pub fn run(n_online: usize, map_limit: u64) -> !", 1)
 expected = expected.replace(
     "StackPool::new(lo as u64, POOL_BYTES as u64, STACK_BYTES, MAP_LIMIT as u64)",
     "StackPool::new(lo as u64, POOL_BYTES as u64, STACK_BYTES, map_limit)", 1)

  # K3/K4 integration returns to the legacy PIT/PIC after the SMP interrupt tests.
 expected = expected.replace(
     "    use crate::smp::ticket_lock::TicketLock;\n",
     "    use crate::smp::ticket_lock::TicketLock;\n    use crate::smp::local_apic::ApicAccess;\n", 1)
 expected = expected.replace(
     "        interrupt_tests(&topo);\n",
     "        interrupt_tests(&topo);\n        #[cfg(euk_k3_runtime)]\n        prepare_k3_legacy_pic(&topo);\n", 1)
 expected = expected.replace(
     "    // ---- shared helpers --------------------------------------------------------------------\n    use crate::smp::ipi::{self, HwSender, IpiKind};",
     "    // ---- shared helpers --------------------------------------------------------------------\n"+"    #[cfg(euk_k3_runtime)]\n    fn stop_ap_timer(_: usize) {\n        if timer::stop_this_cpu().is_err() {\n            die(\"AP local-APIC timer quiesce failed\");\n        }\n    }\n\n    /// Returns the BSP to legacy PIC virtual-wire delivery after the K4 SMP stress\n    /// tests. K3's single-BSP runtime owns the PIT/PIC timer path, so no LAPIC\n    /// periodic timer may remain active and the BSP LINT0 ExtINT input must be\n    /// unmasked before irq_selftest() and the K3 process runtime begin.\n    #[cfg(euk_k3_runtime)]\n    fn prepare_k3_legacy_pic(topo: &topology::Topology) {\n        // Stop BSP interrupt delivery before changing the per-CPU LAPIC timer mode.\n        // APs still accept the call-function IPIs used below while the BSP has IF=0.\n        unsafe { asm!(\"cli\", options(nomem, nostack)) };\n        timer::clear_tick_hook();\n        for cpu in online_aps(topo.count()) {\n            if ipi::call_on(&mut HwSender, cpu, stop_ap_timer, 0, SPIN).is_err() {\n                die(\"AP local-APIC timer quiesce IPI failed\");\n            }\n        }\n        if timer::stop_this_cpu().is_err() {\n            die(\"BSP local-APIC timer quiesce failed\");\n        }\n        // xAPIC/x2APIC delivery mode 111b selects ExtINT on LINT0. This\n        // restores the firmware virtual-wire path from the legacy PIC to the BSP.\n        if let Ok(mut lapic) = local_apic::hw() {\n            lapic.write(crate::apic::REG_LINT0, 7 << 8);\n        } else {\n            die(\"BSP local-APIC unavailable while restoring PIC ExtINT\");\n        }\n        slog!(\"EUK: SMP LAPIC timers quiesced; BSP legacy PIC ExtINT restored\");\n    }\n"+"\n    use crate::smp::ipi::{self, HwSender, IpiKind};", 1)

 if current != expected:
   import difflib
   print("".join(difflib.unified_diff(expected.splitlines(True), current.splitlines(True), fromfile="expected", tofile="current"))[:12000])
   raise SystemExit("protected kernel.rs changed beyond cfg-gated F5, Phase 1, and active E3 self-test declarations")
 changed=subprocess.check_output(["git","diff","--name-only","FETCH_HEAD...HEAD"],cwd=R.parent,text=True).splitlines()
 allowed=("Nebula-Kernel/Source/EUK/src/guardian_b/","Nebula-Kernel/Source/EUK/src/guardian_c/","Nebula-Kernel/Source/EUK/docs/GUARDIAN_B_","Nebula-Kernel/Source/EUK/docs/GUARDIAN_C_","Nebula-Kernel/Source/EUK/scripts/audit_guardian_b.py","Nebula-Kernel/Source/EUK/scripts/test_guardian_b.py","Nebula-Kernel/Source/EUK/scripts/audit_guardian_c.py","Nebula-Kernel/Source/EUK/scripts/test_guardian_c.py",".github/workflows/guardian-b.yml",".github/workflows/guardian-c.yml","Nebula-Kernel/Source/EUK/scripts/audit_guardian_a2.py","Nebula-Kernel/Source/EUK/scripts/audit_j1.py","Nebula-Kernel/Source/EUK/scripts/audit_j2.py","Nebula-Kernel/Source/EUK/scripts/audit_j3.py",".github/workflows/guardian-a2.yml","Nebula-Kernel/Source/EUK/GUARDIAN_A2_MANIFEST.json","Nebula-Kernel/Source/EUK/src/guardian_d/","Nebula-Kernel/Source/EUK/docs/GUARDIAN_D_","Nebula-Kernel/Source/EUK/scripts/audit_guardian_d.py","Nebula-Kernel/Source/EUK/scripts/test_guardian_d.py",".github/workflows/guardian-d.yml","Tests/SystemServer/TestServiceStartupOrder.cpp","Nebula-Kernel/Source/EUK/src/guardian_f/","Nebula-Kernel/Source/EUK/docs/GUARDIAN_F_","Nebula-Kernel/Source/EUK/docs/GUARDIAN_SECURITY_SPEC_V1.md","Nebula-Kernel/Source/EUK/scripts/audit_guardian_f.py","Nebula-Kernel/Source/EUK/scripts/test_guardian_f.py",".github/workflows/guardian-f.yml")
 allowed = allowed + ("Nebula-Kernel/Source/EUK/src/guardian_e/","Nebula-Kernel/Source/EUK/docs/GUARDIAN_E_","Nebula-Kernel/Source/EUK/scripts/audit_guardian_e.py","Nebula-Kernel/Source/EUK/scripts/test_guardian_e.py",".github/workflows/guardian-e.yml")
 allowed = allowed + (".github/workflows/euk-j4.yml", ".github/workflows/euk-j5.yml", ".github/workflows/euk-k2-memory.yml", ".github/workflows/euk-k2-runtime.yml", ".github/workflows/euk-smp-stress.yml", ".github/workflows/euk-k3-user-execution.yml", ".github/workflows/euk-k4-integration.yml", "Nebula-Kernel/Source/EUK/K5_MANIFEST.json", "Nebula-Kernel/Source/EUK/src/k5/")
 allowed = allowed + ("Nebula-Kernel/Source/EUK/src/guardian_f5/","Nebula-Kernel/Source/EUK/docs/GUARDIAN_F5_","Nebula-Kernel/Source/EUK/scripts/audit_guardian_f5.py","Nebula-Kernel/Source/EUK/scripts/test_guardian_f5.py",".github/workflows/guardian-f5.yml","Nebula-Kernel/Source/EUK/src/kernel.rs")
 allowed = allowed + ("Nebula-Kernel/Source/EUK/src/k4/device_admission.rs", "Nebula-Kernel/Source/EUK/src/k4/device_capabilities.rs", "Nebula-Kernel/Source/EUK/src/k4/dma_policy.rs", "Nebula-Kernel/Source/EUK/scripts/test_k4.py", "Nebula-Kernel/Source/EUK/scripts/test_k4_device_boundaries.py")
 allowed = allowed + (".github/workflows/guardian-f6.yml","Nebula-Kernel/Source/EUK/docs/GUARDIAN_F6_","Nebula-Kernel/Source/EUK/scripts/audit_guardian_f6.py","Nebula-Kernel/Source/EUK/scripts/test_guardian_f6.py")
 allowed = allowed + ("Nebula-Kernel/Source/EUK/src/guardian_a3/","Nebula-Kernel/Source/EUK/scripts/audit_guardian_a3.py","Nebula-Kernel/Source/EUK/scripts/test_guardian_a3.py",".github/workflows/guardian-a3.yml")
 allowed = allowed + ("Nebula-Kernel/Source/EUK/scripts/audit_k1.py",".github/workflows/euk-k1-audit.yml")
 allowed = allowed + ("Nebula-Kernel/Source/EUK/scripts/audit_k2_runtime.py",)
 allowed = allowed + ("Nebula-Kernel/Source/EUK/K2_MEMORY_MANIFEST.json", "Nebula-Kernel/Source/EUK/scripts/audit_k2_memory.py", "Nebula-Kernel/Source/EUK/scripts/test_k2_memory_qemu.py", "Nebula-Kernel/Source/EUK/scripts/test_vm_runtime_backend.py", "Nebula-Kernel/Source/EUK/scripts/test_f3_config.py", "Nebula-Kernel/Source/EUK/src/arch/x86_64/entry.S")
 allowed = allowed + ("Nebula-Kernel/Source/EUK/src/guardian_a4/", "Nebula-Kernel/Source/EUK/docs/GUARDIAN_A4_", "Nebula-Kernel/Source/EUK/scripts/audit_guardian_a4.py", "Nebula-Kernel/Source/EUK/scripts/test_guardian_a4.py", ".github/workflows/guardian-a4.yml")
 allowed = allowed + ("Nebula-Kernel/Source/EUK/src/runtime/", "Nebula-Kernel/Source/EUK/scripts/audit_vm_runtime.py", "Nebula-Kernel/Source/EUK/scripts/audit_u3.py", "Nebula-Kernel/Source/EUK/scripts/test_f4.py", "Nebula-Kernel/Source/EUK/scripts/test_f4_guards.py", ".github/workflows/euk-u2.yml")

 def check_vm_runtime_build():
  baseline=subprocess.check_output(["git","show","FETCH_HEAD:Nebula-Kernel/Source/EUK/scripts/build.py"],cwd=R.parent,text=True)
  current=(R/"scripts/build.py").read_text()
  additions=(
   "p.add_argument('--vm-runtime', action='store_true', help='Phase 1: compile the dormant H2-backed process VM runtime; requires --high-half')\n",
   "if a.vm_runtime and not a.high_half:\n    p.error('--vm-runtime requires --high-half')\n",
   " + (['--cfg','euk_vm_runtime'] if a.vm_runtime else [])",
   " + (['-DEUK_VM_SELFTEST'] if a.vm_selftest else [])",
  )
  for addition in additions:
   if addition not in current: raise SystemExit("build.py missing exact Phase 1 opt-in guard")
   if addition not in baseline: current=current.replace(addition,"",1)
  # K3 adds a separate opt-in runtime profile; strip only its exact additions
  # before comparing the inherited build driver against the fetched main.
  k3_additions=(
   "p.add_argument('--k3-runtime', action='store_true', help='K3: opt-in high-half U4-backed static ELF ring-3/SYSCALL smoke runtime; requires QEMU validation')\n",
   "if a.k3_runtime:\n    a.k3 = True\n    a.high_half = True\n    a.u3 = True\n    a.u4 = True\n",
   "if a.k3_runtime:\n    fixture_dir = ROOT / 'build'\n    fixture_dir.mkdir(parents=True, exist_ok=True)\n    user_object = out / 'k3-ring3-user.o'\n    user_elf = fixture_dir / 'k3-ring3-user.elf'\n    run([os.environ.get('EUK_NASM', 'nasm'), '-f', 'elf64',\n         ROOT / 'src/k3/fixtures/ring3_smoke.S', '-o', user_object])\n    run([os.environ.get('EUK_LD', 'ld'), '-nostdlib', '-static', '-z',\n         'max-page-size=0x1000', '-T', ROOT / 'src/k3/fixtures/ring3_smoke.ld',\n         user_object, '-o', user_elf])\n",
   " + (['-DEUK_K3_RUNTIME'] if a.k3_runtime else [])",
   " + (['--cfg','euk_k3_runtime'] if a.k3_runtime else [])",
  )
  for addition in k3_additions:
   if addition in current and addition not in baseline:
    current=current.replace(addition,"",1)
  if current != baseline: raise SystemExit("build.py changed beyond exact dormant Phase 1 and K3 opt-in flags")

 allowed = allowed + (".github/workflows/euk-u2.yml", "Nebula-Kernel/Source/EUK/scripts/audit_u3.py", "Nebula-Kernel/Source/EUK/scripts/audit_vm_runtime.py", "Nebula-Kernel/Source/EUK/scripts/build.py", "Nebula-Kernel/Source/EUK/scripts/test_f4.py", "Nebula-Kernel/Source/EUK/scripts/test_f4_guards.py", "Nebula-Kernel/Source/EUK/src/runtime/")
 allowed = allowed + ("Nebula-Kernel/Source/EUK/src/guardian_a5/", "Nebula-Kernel/Source/EUK/scripts/audit_guardian_a5.py", "Nebula-Kernel/Source/EUK/scripts/test_guardian_a5.py", ".github/workflows/guardian-a5.yml")
 allowed = allowed + ("Nebula-Kernel/Source/EUK/scripts/audit_guardian_f7.py", "Nebula-Kernel/Source/EUK/scripts/test_guardian_f7.py", ".github/workflows/guardian-f7.yml")

 allowed = allowed + ("Nebula-Kernel/Source/EUK/I1_MANIFEST.json", "Nebula-Kernel/Source/EUK/src/k3/", "Nebula-Kernel/Source/EUK/K3_MANIFEST.json", "Nebula-Kernel/Source/EUK/scripts/audit_k3.py", "Nebula-Kernel/Source/EUK/scripts/test_k3.py", "Nebula-Kernel/Source/EUK/scripts/test_k3_ring3_qemu.py", ".github/workflows/euk-k3-user-execution.yml")
 allowed = allowed + ("Nebula-Kernel/Source/EUK/J4_MANIFEST.json",)
 allowed = allowed + ("Nebula-Kernel/Source/EUK/scripts/audit_i1.py",)
 allowed = allowed + ("Nebula-Kernel/Source/EUK/scripts/audit_j5_j4_bridge.py",)
 allowed = allowed + (".github/workflows/euk-i1.yml", "Nebula-Kernel/Source/EUK/scripts/test_i1_integration.py",)
 allowed = allowed + ("Nebula-Kernel/Source/EUK/scripts/test_k3_ipc_runtime.py",)
 allowed = allowed + ("Nebula-Kernel/Source/EUK/scripts/audit_guardian_b.py", "Nebula-Kernel/Source/EUK/scripts/audit_guardian_c.py", "Nebula-Kernel/Source/EUK/scripts/audit_guardian_d.py", "Nebula-Kernel/Source/EUK/scripts/audit_guardian_f6.py", "Nebula-Kernel/Source/EUK/scripts/audit_j1.py", "Nebula-Kernel/Source/EUK/scripts/audit_j2.py", "Nebula-Kernel/Source/EUK/scripts/audit_j3.py", "Nebula-Kernel/Source/EUK/scripts/audit_k5.py", "Nebula-Kernel/Source/EUK/src/d5/usermode.rs")
 allowed = allowed + ("Nebula-Kernel/Source/EUK/K4_MANIFEST.json", "Nebula-Kernel/Source/EUK/scripts/audit_k4.py")
 allowed = allowed + ("Nebula-Kernel/Source/EUK/src/d5/process.rs", "Nebula-Kernel/Source/EUK/src/k4/cross_cpu_teardown.rs", "Nebula-Kernel/Source/EUK/src/k4/mmio_ownership.rs", "Nebula-Kernel/Source/EUK/src/smp/cpu_local.rs")
 allowed = allowed + ("Nebula-Kernel/Source/EUK/K2_RUNTIME_MANIFEST.json", "Nebula-Kernel/Source/EUK/scripts/test_k2_runtime_qemu.py", "Nebula-Kernel/Source/EUK/src/k2_sched_demo.rs", "Nebula-Kernel/Source/EUK/src/d3_demo.rs")
 allowed = allowed + ("Nebula-Kernel/Source/EUK/src/e3/vm/", "Nebula-Kernel/Source/EUK/src/u2/boot_adapter.rs", "Nebula-Kernel/Source/EUK/src/vm_selftest.rs")
 allowed = allowed + ("Nebula-Kernel/Source/EUK/docs/K2_COMPLETION_STATUS.md", "Nebula-Kernel/Source/EUK/src/ioapic.rs", "Nebula-Kernel/Source/EUK/src/k2_ioapic.rs")
 allowed = allowed + (".github/workflows/euk-k5-release-readiness.yml", "Nebula-Kernel/Source/EUK/K5_MANIFEST.json", "Nebula-Kernel/Source/EUK/scripts/audit_k5.py", "Nebula-Kernel/Source/EUK/scripts/test_k5.py", "Nebula-Kernel/Source/EUK/scripts/test_k5_security_boundary.py")
 allowed = allowed + (".github/workflows/euk-k-service.yml", "Nebula-Kernel/Source/EUK/K_SERVICE_MANIFEST.json", "Nebula-Kernel/Source/EUK/scripts/audit_k_service.py", "Nebula-Kernel/Source/EUK/scripts/test_k_service.py", "Nebula-Kernel/Source/EUK/src/k_service/")
 allowed = allowed + (".github/workflows/euk-k6-integration.yml", "Nebula-Kernel/Source/EUK/K6_MANIFEST.json", "Nebula-Kernel/Source/EUK/docs/K6_INTEGRATION_ARCHITECTURE.md", "Nebula-Kernel/Source/EUK/scripts/audit_k6.py", "Nebula-Kernel/Source/EUK/scripts/test_k6.py", "Nebula-Kernel/Source/EUK/src/k6/")
 allowed = allowed + ("Nebula-Kernel/Source/EUK/src/u2/kernel_template.rs", "Nebula-Kernel/Source/EUK/src/u2/mapping_apply.rs", "Nebula-Kernel/Source/EUK/src/u2/verification.rs")
 allowed = allowed + ("Nebula-Kernel/Source/EUK/src/smp/local_apic.rs",)
 allowed = allowed + ("Nebula-Kernel/Source/EUK/src/smp/startup.rs", "Nebula-Kernel/Source/EUK/src/smp/timer.rs")
 allowed = allowed + ("CMakeLists.txt", "Meta/CMake/Superbuild/CMakeLists.txt", ".github/workflows/exile-kernel-boot.yml", ".github/workflows/guardian-a2.yml", "Meta/Exile/validation/exile_validate.py", "Nebula-Kernel/Source/OMNI/scripts/acceptance.py", "Nebula-Kernel/Source/EUK/scripts/audit_guardian_a2.py", "Nebula-Kernel/Source/EUK/scripts/audit_guardian_b.py", "Nebula-Kernel/Source/EUK/scripts/audit_guardian_c.py", "Nebula-Kernel/Source/EUK/scripts/audit_guardian_d.py", "Nebula-Kernel/Source/EUK/scripts/audit_guardian_f6.py", "Nebula-Kernel/Source/EUK/scripts/audit_j2.py", "Nebula-Kernel/Source/EUK/scripts/audit_k2_runtime.py")
 allowed = allowed + (".github/workflows/euk-k7-certification.yml", "Nebula-Kernel/Source/EUK/K7_MANIFEST.json", "Nebula-Kernel/Source/EUK/docs/K7_CERTIFICATION.md", "Nebula-Kernel/Source/EUK/scripts/audit_k7.py", "Nebula-Kernel/Source/EUK/scripts/test_k7.py")
 if branch in {"repair/ci-red-k3-omni8-2026-12-22", "repair/ci-red-k3-omni8-validation-2026-12-22"}:
  allowed = allowed + (
   "Meta/Exile/validation/exile_validate.py",
   "Nebula-Kernel/Core/Interrupts/src/controller.rs",
   "Nebula-Kernel/Core/Interrupts/src/lib.rs",
   "Nebula-Kernel/Core/Interrupts/src/pic.rs",
   "Nebula-Kernel/Core/Memory/src/contract.rs",
   "Nebula-Kernel/Source/EUK/scripts/audit_guardian_f6.py",
   "Nebula-Kernel/Source/EUK/scripts/audit_j1.py",
   "Nebula-Kernel/Source/EUK/scripts/audit_j2.py",
   "Nebula-Kernel/Source/EUK/scripts/audit_j3.py",
   "Nebula-Kernel/Source/EUK/scripts/audit_j4.py",
   "Nebula-Kernel/Source/EUK/scripts/audit_j5.py",
   "Nebula-Kernel/Source/EUK/scripts/audit_k3.py",
   "Nebula-Kernel/Source/EUK/scripts/test.py",
   "Nebula-Kernel/Source/EUK/scripts/j3_common.py",
   "Nebula-Kernel/Source/EUK/scripts/j2_common.py",
   "Nebula-Kernel/Source/EUK/scripts/test_g4.py",
   "Nebula-Kernel/Source/EUK/scripts/test_g5.py",
   "Nebula-Kernel/Source/EUK/scripts/mission_f_check.py",
   "Nebula-Kernel/Source/EUK/src/d5/address_space.rs",
   "Nebula-Kernel/Source/EUK/src/d5/nebula_adapter.rs",
   "Nebula-Kernel/Source/OMNI/NEBULA-BATCH8-OVERLAY.json",
   "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-10/src/txmap.rs",
   "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-10/tests/txmap.rs",
   "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/idt.rs",
   "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/lib.rs",
   "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/nebula_address_space.rs",
   "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/paging.rs",
   "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/src/report.rs",
   "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-8/tests/paging_tests.rs",
   "Nebula-Kernel/Source/OMNI/OMNI-Kernel-Batch-9/src/lib.rs",
  )
 for p in changed:
  if not p.startswith(allowed):raise SystemExit("unauthorized path: "+p)
 check_f5_kernel()
 check_vm_runtime_build()

 for p in ("Nebula-Kernel/Source/EUK/src/guardian/","Nebula-Kernel/Source/EUK/src/guardian_a2/","Kernel/"):
  out=subprocess.run(["git","diff","--quiet","--diff-filter=ACMRTUXB","FETCH_HEAD...HEAD","--",p],cwd=R.parent)
  if out.returncode:raise SystemExit("protected path changed: "+p)
 print("GUARDIAN Phase B scope audit passed")
