# J4 Baseline Report

- Repository: `Bryanna-21/EXILE-OS`
- Verified `main` tip used as J4 baseline: `6a1c3cd381016ce32fa42a4c6ee10e04f72c9202`
- This is merge commit for PR #117, “Add EUK J3 interrupt delivery coordination”.
- J3 branch: `delivery/euk-j3-interrupt-delivery-2026-12-11`; its merge commit is present at the selected main tip.
- J4 target branch: `delivery/euk-j4-interrupt-controller-abstraction-2026-12-12` (created separately from the baseline; no J4 commit or PR is made by this package).
- Build script baseline blob: `709e01b8c781b493c465b9b2801f002f79a74b9c`.
- Kernel module baseline blob: `ebdd8d50c21b16b3175a0d035a61c233e395c5fb`.

Inspected actual APIs: J1 `InterruptHandle` identity accessors and `InterruptRegistry`; I1 `DeviceTable`; J2 `BindingRegistry`, `BindingHandle`, `BindingState`, `VectorList`, and sealed `IrqOperations`; J3 `DeliveryHandle`/`DeliveryId`; and the authoritative `irq.rs` vector classification, `IrqTable`, and dispatch contracts.

J4 reuses identity/validation only. It does not claim J1 resources, create J2 bindings, or run J3 delivery. Repository source and build script were fetched through the connected GitHub integration. A local full clone was unavailable in the packaging environment, so full repository builds and regression scripts cannot be claimed as locally executed.
