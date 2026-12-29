//! The reads a step opens with, run side by side (T448).
//!
//! The turn loop takes a step's calls one at a time, in the model's order, and that is where refusals, approvals,
//! numbering and saving stay. This only has answers ready for it: the unbroken row of calls at the start of the step
//! that read, need nobody's yes and can't wait for each other is started together, and the loop picks up each answer in
//! its turn. They run inside the turn's own task, so they are the same person's (a locked chat) and end with it (Stop).

use crate::llm::types::ToolCall;
use futures_util::{future::BoxFuture, stream::FuturesUnordered, FutureExt, StreamExt};
use serde_json::Value;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::future::Future;
use std::sync::Arc;
use tokio::sync::Semaphore;

const AT_ONCE: usize = 4;
const AT_ONCE_PER_HOST: usize = 2;

/// Does this tool only read? An MCP server's own word counts for this alone, never for whether a call is asked about.
pub(super) fn reads(name: &str) -> bool {
    matches!(name, "smart_fetch" | "smart_search" | "read" | "grep") || crate::mcp::is_mcp_tool(name) && crate::mcp::manager().only_reads(name)
}

/// Whom a call asks: the sites of its pages, its MCP server, the search engines.
pub(super) fn hosts(name: &str, arguments: &str) -> BTreeSet<String> {
    let args: Value = serde_json::from_str(arguments).unwrap_or(Value::Null);
    if let Some((server, _)) = crate::mcp::parse_qualified(name) {
        return [format!("mcp {server}")].into();
    }
    match name {
        "smart_search" => ["search".to_string()].into(),
        "smart_fetch" => args["urls"].as_array().into_iter().flatten().chain([&args["url"]]).filter_map(|u| crate::tools::web_util::host_of(u.as_str()?)).collect(),
        _ => BTreeSet::new(),
    }
}

/// Only waiting on others takes long enough to gain by: files are read in less time than it takes to look at the row.
pub(super) fn worth_it(calls: &[ToolCall]) -> bool {
    calls.iter().filter(|c| !hosts(&c.function.name, &c.function.arguments).is_empty()).count() > 1
}

pub(super) struct Ahead<'a, T> {
    ids: HashSet<String>,
    going: FuturesUnordered<BoxFuture<'a, (String, T)>>,
    done: HashMap<String, T>,
}

impl<'a, T: Send + 'a> Ahead<'a, T> {
    /// `row`: each call's id, whom it asks, and the call itself, which begins when there is room for it.
    pub fn start<F: Future<Output = T> + Send + 'a>(row: impl IntoIterator<Item = (String, BTreeSet<String>, F)>) -> Self {
        let room = Arc::new(Semaphore::new(AT_ONCE));
        let mut by_host: HashMap<String, Arc<Semaphore>> = HashMap::new();
        let mut ids = HashSet::new();
        let going = FuturesUnordered::new();
        for (id, hosts, call) in row {
            ids.insert(id.clone());
            // In the order of their names, so that two calls never wait for each other.
            let hosts: Vec<_> = hosts.into_iter().map(|h| by_host.entry(h).or_insert_with(|| Arc::new(Semaphore::new(AT_ONCE_PER_HOST))).clone()).collect();
            let room = room.clone();
            going.push(
                async move {
                    let mut held = Vec::new();
                    for s in hosts.into_iter().chain([room]) {
                        held.push(s.acquire_owned().await);
                    }
                    (id, call.await)
                }
                .boxed(),
            );
        }
        Self { ids, going, done: HashMap::new() }
    }

    pub fn has(&self, id: &str) -> bool {
        self.ids.contains(id)
    }

    /// This call's answer, once it is there; the others go on meanwhile. `None`: it is not in the row.
    pub async fn take(&mut self, id: &str) -> Option<T> {
        if !self.has(id) {
            return None;
        }
        while !self.done.contains_key(id) {
            let (id, out) = self.going.next().await?;
            self.done.insert(id, out);
        }
        self.done.remove(id)
    }

    /// This call's answer if it is there already.
    pub fn ready(&mut self, id: &str) -> Option<T> {
        while let Some(Some((id, out))) = self.going.next().now_or_never() {
            self.done.insert(id, out);
        }
        self.done.remove(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    use std::time::Duration;
    use tokio::time::sleep;

    fn on(host: &str) -> BTreeSet<String> {
        if host.is_empty() { BTreeSet::new() } else { [host.to_string()].into() }
    }

    #[tokio::test]
    async fn answers_come_in_the_order_asked_for_whichever_is_done_first() {
        // Each waits for the one behind it: one after another, none would ever end.
        let gates: Vec<_> = (0..4).map(|_| Arc::new(tokio::sync::Notify::new())).collect();
        gates[3].notify_one();
        let mut ahead = Ahead::start((0..4usize).map(|i| {
            let gates = gates.clone();
            (i.to_string(), on(""), async move {
                gates[i].notified().await;
                if i > 0 { gates[i - 1].notify_one() }
                i
            })
        }));
        for i in 0..4 {
            assert_eq!(ahead.take(&i.to_string()).await, Some(i));
        }
        assert_eq!(ahead.take("0").await, None, "an answer is given once");
        assert_eq!(ahead.take("not in the row").await, None);
    }

    #[tokio::test]
    async fn four_at_once_and_two_at_one_host() {
        // The last case: those that wait for their host take nobody else's room.
        for (hosts, want) in [(vec![""; 9], 4), (vec!["a"; 5], 2), (vec!["a", "a", "a", "a", "b", "c"], 4)] {
            let (now, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
            let mut ahead = Ahead::start(hosts.iter().enumerate().map(|(i, host)| {
                let (now, most) = (now.clone(), most.clone());
                (i.to_string(), on(host), async move {
                    most.fetch_max(now.fetch_add(1, SeqCst) + 1, SeqCst);
                    sleep(Duration::from_millis(30)).await;
                    now.fetch_sub(1, SeqCst);
                })
            }));
            for i in 0..hosts.len() {
                ahead.take(&i.to_string()).await.unwrap();
            }
            assert_eq!(most.load(SeqCst), want, "{hosts:?}");
        }
    }

    #[tokio::test]
    async fn one_that_panics_or_hangs_leaves_the_others_and_all_end_with_the_row() {
        struct Ends(Arc<AtomicUsize>);
        impl Drop for Ends {
            fn drop(&mut self) {
                self.0.fetch_add(1, SeqCst);
            }
        }
        let ended = Arc::new(AtomicUsize::new(0));
        let mut ahead = Ahead::start((0..3).map(|i| {
            let ends = Ends(ended.clone());
            let call = async move {
                let _ends = ends;
                match i {
                    0 => panic!("a bug in a tool"),
                    1 => 1,
                    _ => std::future::pending().await,
                }
            };
            (i.to_string(), on(""), std::panic::AssertUnwindSafe(call).catch_unwind())
        }));
        assert!(ahead.take("0").await.unwrap().is_err());
        assert_eq!(ahead.take("1").await.unwrap().unwrap(), 1);
        // Stop lets go of the wait first, then of the row.
        assert!(tokio::time::timeout(Duration::from_millis(50), ahead.take("2")).await.is_err());
        assert_eq!(ended.load(SeqCst), 2);
        drop(ahead);
        assert_eq!(ended.load(SeqCst), 3, "nothing goes on behind the turn's back");
    }

    #[tokio::test]
    async fn at_a_stop_those_that_are_done_have_their_answer() {
        let mut ahead = Ahead::start((0..3).map(|i| {
            (i.to_string(), on(""), async move {
                match i {
                    0 => std::future::pending().await,
                    1 => sleep(Duration::from_millis(5)).await,
                    _ => {}
                }
                i
            })
        }));
        assert!(tokio::time::timeout(Duration::from_millis(1), ahead.take("0")).await.is_err());
        assert_eq!((ahead.ready("0"), ahead.ready("2")), (None, Some(2)));
        sleep(Duration::from_millis(20)).await;
        assert_eq!((ahead.ready("1"), ahead.ready("2")), (Some(1), None), "done while nobody looked; and given once");
    }

    /// A locked chat's reads run as the person who opened it, and each hides the saved secrets in what it writes.
    #[tokio::test]
    async fn each_call_is_the_same_persons() {
        use crate::chat_lock::{as_holder, current_holder, Holder};
        let me = Holder::Device("mine".into());
        let seen = as_holder(me.clone(), async {
            let mut ahead = Ahead::start((0..3).map(|i| (i.to_string(), on(""), async { tokio::task::yield_now().await; current_holder() })));
            [ahead.take("2").await, ahead.take("0").await, ahead.take("1").await]
        })
        .await;
        assert!(seen.iter().all(|h| h.as_ref() == Some(&me)));
    }

    #[test]
    fn whom_a_call_asks() {
        let of = |name, args: serde_json::Value| hosts(name, &args.to_string()).into_iter().collect::<Vec<_>>();
        assert_eq!(of("smart_fetch", json!({ "urls": ["https://B.org/x", "https://a.org:8080", "https://b.org/y", 3] })), ["a.org", "b.org"]);
        assert_eq!(of("smart_fetch", json!({ "url": "http://a.org" })), ["a.org"]);
        assert_eq!(of("smart_search", json!({ "query": "x" })), ["search"]);
        assert_eq!(of("mcp__0a1b2c3d__find", json!({})), ["mcp 0a1b2c3d"]);
        assert!(of("read", json!({ "path": "a.txt" })).is_empty());
        assert!(reads("grep") && !reads("bash") && !reads("write") && !reads("http_request"));
    }
}
