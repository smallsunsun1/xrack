use super::*;
use std::sync::atomic::{AtomicU32, Ordering};

#[test]
fn discovers_only_verified_local_instances_and_forgets_dropped_hosts() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let hits = Arc::new(AtomicU32::new(0));
    let observed = hits.clone();
    let host = Server::start(a.path(), "live.ui", "Demo", &["read@1"], move |call| {
        observed.fetch_add(1, Ordering::Relaxed);
        Ok(call.args)
    })
    .unwrap();
    let id = host.info.session_id.clone();
    let epoch = host.info.epoch.clone();
    let list = discover(a.path()).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].session_id, id);
    assert!(discover(b.path()).unwrap().is_empty());
    let ask = |root: &Path, ep: &str, op: &str| {
        request(root, &id, Some(ep), "test", op, json!({"key":"root"}))
    };
    assert_eq!(ask(a.path(), &epoch, "read@1").unwrap()["key"], "root");
    assert!(ask(b.path(), &epoch, "read@1").is_err());
    assert!(ask(a.path(), "stale", "read@1").is_err());
    assert_eq!(
        ask(a.path(), &epoch, "write@1").unwrap_err().code,
        "CAPABILITY_MISSING"
    );
    assert_eq!(hits.load(Ordering::Relaxed), 1);
    let mut meta = read_meta(host.path.parent().unwrap(), &host.info.workspace_id, &id).unwrap();
    meta.secret = random_id().unwrap();
    assert!(
        runtime()
            .unwrap()
            .block_on(async {
                timeout(TIMEOUT, exchange(&meta, "fake", "read@1", json!({})))
                    .await
                    .unwrap()
            })
            .is_err()
    );
    assert_eq!(hits.load(Ordering::Relaxed), 1);
    assert!(ask(a.path(), &epoch, "read@1").is_ok());
    drop(host);
    assert!(discover(a.path()).unwrap().is_empty());
    assert!(ask(a.path(), &epoch, "read@1").is_err());
}

#[test]
fn concurrent_connections_preserve_session_identity() {
    let tmp = tempfile::tempdir().unwrap();
    let server = Server::start(tmp.path(), "studio.local", "Studio", &["echo"], |call| {
        Ok(call.args)
    })
    .unwrap();
    let other =
        Server::start(tmp.path(), "studio.local", "Other", &[], |_| unreachable!()).unwrap();
    assert_eq!(discover(tmp.path()).unwrap().len(), 2);
    std::thread::scope(|scope| {
        for id in 0..6 {
            let server = &server;
            let dir = tmp.path();
            scope.spawn(move || {
                assert_eq!(
                    request(
                        dir,
                        &server.info.session_id,
                        None,
                        "test",
                        "echo",
                        json!({"id":id})
                    )
                    .unwrap()["id"],
                    id
                );
            });
        }
    });
    drop(other);
    assert_eq!(discover(tmp.path()).unwrap().len(), 1);
}

#[test]
fn rejects_untrusted_paths_and_oversized_frames() {
    let tmp = tempfile::tempdir().unwrap();
    assert!(read_meta(tmp.path(), "x", "../outside").is_err());
    let mut packet = 0xffff_ffffu32.to_le_bytes().to_vec();
    packet.extend_from_slice(b"{}");
    assert!(
        runtime()
            .unwrap()
            .block_on(read_frame::<Value>(&mut &packet[..], REQUEST_LIMIT))
            .is_err()
    );
}

#[test]
fn oversized_messages_do_not_look_like_lost_sessions() {
    let tmp = tempfile::tempdir().unwrap();
    let host = Server::start(tmp.path(), "live.ui", "Demo", &["page"], |call| {
        assert!(call.args.get("never_sent").is_none());
        Ok(json!({"text":"x".repeat(call.args["size"].as_u64().unwrap() as usize)}))
    })
    .unwrap();
    let send = |args| {
        request(
            tmp.path(),
            &host.info.session_id,
            None,
            "test",
            "page",
            args,
        )
    };
    assert_eq!(
        send(json!({"never_sent":"x".repeat(REQUEST_LIMIT)}))
            .unwrap_err()
            .code,
        "LIMIT_EXCEEDED"
    );
    assert_eq!(
        send(json!({"size":REPLY_LIMIT})).unwrap_err().code,
        "LIMIT_EXCEEDED"
    );
    assert_eq!(send(json!({"size":2})).unwrap(), json!({"text":"xx"}));
}
