# Mission F scope boundary

Mission F constructs and validates an inactive page-table root. It does not perform address-space activation, user-mode execution, SMP page-table mutation, or remote TLB shootdown.

The existing bootstrap mapping remains the active mapping. No module in this bundle writes CR3. A future activation mission must separately define root handoff, interrupt/preemption constraints, per-CPU address-space state, TLB generation tracking, and shootdown acknowledgements.
