use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

#[tokio::test]
async fn same_account_waits_for_the_previous_holder() {
    let locks = AccountBrowserLocks::new();
    let first = locks.acquire("account-a").await;

    let waiting = {
        let locks = locks.clone();
        tokio::spawn(async move {
            let _guard = locks.acquire("account-a").await;
            true
        })
    };

    // 上一个持有者尚未释放，第二个请求必须仍处于等待状态。
    let blocked = tokio::time::timeout(Duration::from_millis(80), waiting).await;
    assert!(blocked.is_err(), "同账号并发请求必须串行等待");

    drop(first);

    let second = locks.acquire("account-a").await;
    assert_eq!(second.account_id(), "account-a");
}

#[tokio::test]
async fn different_accounts_do_not_block_each_other() {
    let locks = AccountBrowserLocks::new();
    let account_a = locks.acquire("account-a").await;

    let account_b = tokio::time::timeout(Duration::from_millis(200), locks.acquire("account-b"))
        .await
        .expect("不同账号不得互相阻塞");

    assert_eq!(account_a.account_id(), "account-a");
    assert_eq!(account_b.account_id(), "account-b");
}

#[tokio::test]
async fn released_account_can_be_acquired_again() {
    let locks = AccountBrowserLocks::new();
    for _ in 0..3 {
        let guard = locks.acquire("account-a").await;
        assert_eq!(guard.account_id(), "account-a");
    }
}

#[tokio::test]
async fn concurrent_acquisitions_are_observed_one_at_a_time() {
    let locks = AccountBrowserLocks::new();
    let active = std::sync::Arc::new(AtomicUsize::new(0));
    let max_seen = std::sync::Arc::new(AtomicUsize::new(0));

    let mut tasks = Vec::new();
    for _ in 0..4 {
        let locks = locks.clone();
        let active = std::sync::Arc::clone(&active);
        let max_seen = std::sync::Arc::clone(&max_seen);
        tasks.push(tokio::spawn(async move {
            let _guard = locks.acquire("account-a").await;
            let current = active.fetch_add(1, Ordering::SeqCst) + 1;
            max_seen.fetch_max(current, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(5)).await;
            active.fetch_sub(1, Ordering::SeqCst);
        }));
    }
    for task in tasks {
        task.await.expect("任务不应 panic");
    }

    assert_eq!(max_seen.load(Ordering::SeqCst), 1, "同账号只允许一个实例");
}
