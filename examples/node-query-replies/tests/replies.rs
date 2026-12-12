use std::cell::Cell;
use std::fs;
use std::time::Duration;

use node_query_replies::{DIJKSTRA, Query, wait_for, write};

#[test]
fn writes_each_reply_and_the_era_they_answer() {
    let dir = std::env::temp_dir().join(format!("node-query-replies-{}", std::process::id()));
    let replies = [
        (Query::CurrentEra, vec![0x07]),
        (Query::ChainBlockNo, vec![0x81, 0x00]),
    ];
    write(&dir, DIJKSTRA, &replies).unwrap();
    let mut names: Vec<_> = fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(
        names,
        ["GetChainBlockNo.cbor", "GetCurrentEra.cbor", "source.json"]
    );
    assert_eq!(
        fs::read(dir.join("GetChainBlockNo.cbor")).unwrap(),
        [0x81, 0x00]
    );
    assert_eq!(
        fs::read_to_string(dir.join("source.json")).unwrap(),
        "{\"era\": 7}\n"
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[tokio::test(start_paused = true)]
async fn waits_until_an_attempt_succeeds() {
    let tries = Cell::new(0);
    let found = wait_for(Duration::from_secs(10), Duration::from_secs(1), || {
        tries.set(tries.get() + 1);
        let now = tries.get();
        async move {
            if now < 3 {
                Err(format!("try {now}"))
            } else {
                Ok(now)
            }
        }
    })
    .await;
    assert_eq!(found, Ok(3));
}

#[tokio::test(start_paused = true)]
async fn gives_the_last_reason_when_the_wait_runs_out() {
    let tries = Cell::new(0);
    let found: Result<(), String> =
        wait_for(Duration::from_secs(10), Duration::from_secs(1), || {
            tries.set(tries.get() + 1);
            let now = tries.get();
            async move { Err(format!("try {now}")) }
        })
        .await;
    let reason = found.unwrap_err();
    assert!(reason.starts_with("waited 10s"), "{reason}");
    assert!(
        reason.ends_with(&format!("try {}", tries.get())),
        "{reason}"
    );
    assert!(tries.get() > 1);
}

#[test]
fn sends_every_query_once_in_order() {
    let names: Vec<_> = Query::ALL.iter().map(|query| query.name()).collect();
    assert_eq!(
        names,
        [
            "GetCurrentEra",
            "GetChainPoint",
            "GetChainBlockNo",
            "GetEpochNo",
            "GetCurrentPParams",
            "GetUTxOWhole"
        ]
    );
}
