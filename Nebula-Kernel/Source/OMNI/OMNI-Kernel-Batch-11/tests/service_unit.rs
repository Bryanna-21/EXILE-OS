//! Hosted tests for the bounded OMNI service directory and per-client channel broker.

use omni11::caps::{Handle, ObjectType, Rights};
use omni11::ipc::State;
use omni11::service::ServiceDirectory;
use omni11::status;
#[path = "../../OMNI-Kernel-Batch-9/tests/common/mod.rs"]
mod common;
use common::*;

fn registered_service(state: &mut State, directory: &mut ServiceDirectory) -> (Handle, Handle) {
    let authority = state.create_service_authority(3).unwrap();
    let (_, listener) = state.create_pair(3).unwrap();
    directory
        .register(state, 3, authority, listener, b"echo")
        .unwrap();
    (authority, listener)
}

#[test]
fn service_connect_creates_private_channel_and_accept_transfers_server_end() {
    let mut state = State::new();
    let mut directory = ServiceDirectory::new();
    registered_service(&mut state, &mut directory);

    let client = directory.connect(&mut state, 2, b"echo").unwrap();
    assert_eq!(directory.pending(3, b"echo"), Ok(1));
    let server = directory.accept(3, b"echo").unwrap().unwrap();
    assert_eq!(directory.pending(3, b"echo"), Ok(0));

    let (client_object, _) = state
        .resolve(2, client, ObjectType::Channel, Rights::WRITE)
        .unwrap();
    let (server_object, _) = state
        .resolve(3, server, ObjectType::Channel, Rights::READ)
        .unwrap();
    assert_eq!(state.peer_of(client_object), Some(server_object));
    assert_eq!(state.peer_of(server_object), Some(client_object));

    state
        .commit_send(2, server_object, b"ping", 1, 1, 7, &[])
        .unwrap();
    let mut payload = [0; 1024];
    let message = state.take(3, server_object, &mut payload).unwrap().unwrap();
    assert_eq!(&payload[..message.len], b"ping");
    assert_eq!(message.request_id, 7);

    state
        .commit_send(3, client_object, b"pong", 1, 2, 8, &[])
        .unwrap();
    let reply = state.take(2, client_object, &mut payload).unwrap().unwrap();
    assert_eq!(&payload[..reply.len], b"pong");
    assert_eq!(reply.request_id, 8);
}

#[test]
fn service_registration_enforces_name_owner_and_uniqueness() {
    let mut state = State::new();
    let mut directory = ServiceDirectory::new();
    let (authority, listener) = registered_service(&mut state, &mut directory);

    assert_eq!(
        directory.register(&mut state, 3, authority, listener, b"echo"),
        Err(status::BUSY)
    );
    assert_eq!(
        directory.register(&mut state, 3, authority, listener, b"BadName"),
        Err(status::INVALID_ARGUMENT)
    );
    assert_eq!(
        directory.register(&mut state, 3, listener, listener, b"other"),
        Err(status::INVALID_HANDLE)
    );
    assert_eq!(
        directory.connect(&mut state, 3, b"echo"),
        Err(status::ACCESS_DENIED)
    );
    assert_eq!(directory.accept(2, b"echo"), Err(status::ACCESS_DENIED));
    assert_eq!(directory.accept(3, b"missing"), Err(status::INVALID_HANDLE));
}

#[test]
fn service_pending_queue_is_bounded_and_reusable_after_accept() {
    let mut state = State::new();
    let mut directory = ServiceDirectory::new();
    registered_service(&mut state, &mut directory);

    for _ in 0..4 {
        directory.connect(&mut state, 2, b"echo").unwrap();
    }
    assert_eq!(directory.pending(3, b"echo"), Ok(4));
    assert_eq!(
        directory.connect(&mut state, 2, b"echo"),
        Err(status::WOULD_BLOCK)
    );
    for _ in 0..4 {
        assert!(directory.accept(3, b"echo").unwrap().is_some());
    }
    assert_eq!(directory.pending(3, b"echo"), Ok(0));
    assert!(directory.connect(&mut state, 2, b"echo").is_ok());
}

#[test]
fn unregister_releases_unaccepted_connections_and_owner_exit_removes_names() {
    let w = world(false);
    let mut state = State::new();
    let mut directory = ServiceDirectory::new();
    registered_service(&mut state, &mut directory);

    let before = state.table(3).unwrap().len();
    directory.connect(&mut state, 2, b"echo").unwrap();
    directory.connect(&mut state, 2, b"echo").unwrap();
    assert_eq!(state.table(3).unwrap().len(), before + 2);
    assert_eq!(directory.pending(3, b"echo"), Ok(2));

    directory
        .unregister(&mut state, 3, b"echo", &w.k.sched)
        .unwrap();
    assert_eq!(directory.registered(), 0);
    assert_eq!(directory.accept(3, b"echo"), Err(status::INVALID_HANDLE));
    assert_eq!(state.table(3).unwrap().len(), before);

    let authority = state.create_service_authority(3).unwrap();
    let listener = state.create_pair(3).unwrap().1;
    directory
        .register(&mut state, 3, authority, listener, b"echo")
        .unwrap();
    directory.owner_exited(3);
    state.cleanup_space(3, &w.k.sched);
    assert_eq!(directory.registered(), 0);
}
