use super::{
    config::H5Config, coordinator::H5Coordinator, error::H5Error, lifecycle::WorkerState,
    pressure::PressureController, sample::PressureSample, worker::WorkerLifecycle,
};
use crate::{
    frame_alloc::{FrameAllocator, FrameRange},
    h2::{H2Memory, constraints::AllocationConstraints, owner::FrameOwner},
    h3::{Reclaimer, config::H3Config, pressure::Pressure, priority::Priority},
};

#[test]
fn pressure_escalates_immediately_and_recovers_with_hysteresis() {
    let mut c = PressureController::new();
    assert!(c.observe(Pressure::Critical, 3).unwrap().escalated);
    assert!(c.observe(Pressure::Normal, 3).is_none());
    assert!(c.observe(Pressure::Normal, 3).is_none());
    let recovered = c.observe(Pressure::Normal, 3).unwrap();
    assert!(!recovered.escalated);
    assert_eq!(c.current(), Pressure::Normal);
}
#[test]
fn worker_lifecycle_rejects_duplicate_start_and_running_shutdown() {
    let mut w = WorkerLifecycle::new();
    assert_eq!(w.start(), Ok(()));
    assert_eq!(w.start(), Err(H5Error::WorkerState));
    w.begin().unwrap();
    assert_eq!(w.shutdown(), Err(H5Error::WorkerState));
    w.finish().unwrap();
    w.shutdown().unwrap();
    assert_eq!(w.state(), WorkerState::Stopped);
    w.restart().unwrap();
    assert_eq!(w.state(), WorkerState::Ready);
}
#[test]
fn invalid_configuration_is_rejected() {
    let mut config = H5Config::conservative();
    config.max_reclaims_per_step[3] = 33;
    assert_eq!(
        H5Coordinator::new(config).err(),
        Some(H5Error::InvalidConfiguration)
    );
}
#[test]
fn duplicate_samples_are_coalesced_and_stale_samples_rejected() {
    let mut frames = FrameAllocator::<4, 8>::new();
    frames
        .add_range(FrameRange::new(0x1000, 32).unwrap())
        .unwrap();
    let mut memory = H2Memory::<4, 8, 8>::new(&mut frames);
    let mut reclaimer = Reclaimer::new(&mut memory, H3Config::default()).unwrap();
    let mut h5 = H5Coordinator::new(H5Config::default()).unwrap();
    h5.start().unwrap();
    let normal = PressureSample::from_h3(reclaimer.statistics(), 10, 1);
    h5.tick(&mut reclaimer, normal, 10).unwrap();
    assert!(h5.tick(&mut reclaimer, normal, 11).unwrap().suppressed);
    assert_eq!(h5.telemetry().coalesced_samples, 1);
    assert_eq!(
        h5.tick(
            &mut reclaimer,
            PressureSample::new(Pressure::High, 1, 2),
            100
        ),
        Err(H5Error::StaleSample)
    );
}
#[test]
fn pressure_step_uses_h3_plan_and_bounded_reclaimer_path() {
    let mut frames = FrameAllocator::<4, 8>::new();
    frames
        .add_range(FrameRange::new(0x1000, 64).unwrap())
        .unwrap();
    let mut memory = H2Memory::<4, 8, 8>::new(&mut frames);
    let handles = [
        memory
            .allocate(FrameOwner::Cache, AllocationConstraints::new(1))
            .unwrap(),
        memory
            .allocate(FrameOwner::Cache, AllocationConstraints::new(1))
            .unwrap(),
        memory
            .allocate(FrameOwner::Cache, AllocationConstraints::new(1))
            .unwrap(),
    ];
    let mut reclaimer = Reclaimer::new(&mut memory, H3Config::default()).unwrap();
    for handle in handles {
        reclaimer
            .register(handle, FrameOwner::Cache, Priority::Background, true)
            .unwrap();
    }
    let mut config = H5Config::default();
    config.max_reclaims_per_step = [0, 1, 2, 3];
    config.cooldown_ticks = 1;
    let mut h5 = H5Coordinator::new(config).unwrap();
    h5.start().unwrap();
    let out = h5
        .tick(
            &mut reclaimer,
            PressureSample::new(Pressure::Critical, 5, 1),
            5,
        )
        .unwrap();
    assert_eq!(out.attempted, 3);
    assert_eq!(out.reclaimed, 3);
    assert_eq!(out.pages_relinquished, 3);
    h5.audit(&reclaimer).unwrap();
}
#[test]
fn cooldown_suppresses_a_second_distinct_pressure_sample() {
    let mut frames = FrameAllocator::<4, 8>::new();
    frames
        .add_range(FrameRange::new(0x1000, 32).unwrap())
        .unwrap();
    let mut memory = H2Memory::<4, 8, 8>::new(&mut frames);
    let mut reclaimer = Reclaimer::new(&mut memory, H3Config::default()).unwrap();
    let mut config = H5Config::default();
    config.cooldown_ticks = 10;
    let mut h5 = H5Coordinator::new(config).unwrap();
    h5.start().unwrap();
    let first = h5
        .tick(&mut reclaimer, PressureSample::new(Pressure::High, 1, 1), 1)
        .unwrap();
    assert!(!first.suppressed);
    let second = h5
        .tick(&mut reclaimer, PressureSample::new(Pressure::High, 2, 2), 2)
        .unwrap();
    assert!(second.suppressed);
}
#[test]
fn shutdown_blocks_more_work_and_restart_is_explicit() {
    let mut frames = FrameAllocator::<2, 2>::new();
    frames
        .add_range(FrameRange::new(0x1000, 8).unwrap())
        .unwrap();
    let mut memory = H2Memory::<2, 2, 2>::new(&mut frames);
    let mut reclaimer = Reclaimer::new(&mut memory, H3Config::default()).unwrap();
    let mut h5 = H5Coordinator::new(H5Config::default()).unwrap();
    h5.start().unwrap();
    h5.shutdown().unwrap();
    assert_eq!(
        h5.tick(
            &mut reclaimer,
            PressureSample::new(Pressure::Normal, 1, 1),
            1
        ),
        Err(H5Error::WorkerState)
    );
    h5.restart().unwrap();
    assert_eq!(h5.state(), WorkerState::Ready);
}

#[test]
fn pinned_h3_candidate_is_not_reclaimed_and_reports_no_progress() {
    let mut frames = FrameAllocator::<4, 8>::new();
    frames
        .add_range(FrameRange::new(0x1000, 32).unwrap())
        .unwrap();
    let mut memory = H2Memory::<4, 8, 8>::new(&mut frames);
    let handle = memory
        .allocate(FrameOwner::Cache, AllocationConstraints::new(1))
        .unwrap();
    let mut reclaimer = Reclaimer::new(&mut memory, H3Config::default()).unwrap();
    let id = reclaimer
        .register(handle, FrameOwner::Cache, Priority::Background, true)
        .unwrap();
    let pin = reclaimer.pin(id).unwrap();
    let mut h5 = H5Coordinator::new(H5Config::default()).unwrap();
    h5.start().unwrap();
    let out = h5
        .tick(
            &mut reclaimer,
            PressureSample::new(Pressure::Critical, 2, 1),
            2,
        )
        .unwrap();
    assert_eq!(out.planned, 0);
    assert!(out.no_progress);
    reclaimer.unpin(pin).unwrap();
    reclaimer.audit().unwrap();
}
#[test]
fn sequence_regression_is_rejected_without_a_second_reclaim_batch() {
    let mut frames = FrameAllocator::<2, 2>::new();
    frames
        .add_range(FrameRange::new(0x1000, 16).unwrap())
        .unwrap();
    let mut memory = H2Memory::<2, 2, 2>::new(&mut frames);
    let mut reclaimer = Reclaimer::new(&mut memory, H3Config::default()).unwrap();
    let mut h5 = H5Coordinator::new(H5Config::default()).unwrap();
    h5.start().unwrap();
    h5.tick(
        &mut reclaimer,
        PressureSample::new(Pressure::Normal, 4, 5),
        4,
    )
    .unwrap();
    assert_eq!(
        h5.tick(&mut reclaimer, PressureSample::new(Pressure::High, 5, 4), 5),
        Err(H5Error::SequenceRegression)
    );
}
