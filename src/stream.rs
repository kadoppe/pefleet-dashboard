//! One independently replaceable update per known queue, in discovery order.
use crate::{
    Error, Result,
    core::{self, incompatible},
    process::Producer,
};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

struct Slot {
    home: String,
    name: String,
    pending: Option<Value>,
    answered: bool,
}

#[derive(Default)]
struct Buffer {
    slots: Vec<Slot>,
    since: Option<Instant>,
    failure: Option<Error>,
}

impl Buffer {
    fn accept(&mut self, mut v: Value, all: bool, texts: bool) -> Result<()> {
        if all && self.since.is_none() {
            if v["stream"] != "queues" {
                return Err(incompatible());
            }
            let mut homes = HashSet::new();
            for item in v["queues"].as_array().ok_or_else(incompatible)? {
                let home = item["home"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or_else(incompatible)?;
                if !homes.insert(home) {
                    return Err(incompatible());
                }
                self.slots.push(Slot {
                    home: home.into(),
                    name: item["name"].as_str().ok_or_else(incompatible)?.into(),
                    pending: None,
                    answered: false,
                });
            }
            if self.slots.is_empty() {
                return Err(incompatible());
            }
            self.since = Some(Instant::now());
            return Ok(());
        }
        let hide = all && v["stream"] == "hide" && v.get("queue").is_none();
        let home = if hide {
            v["home"].as_str().ok_or_else(incompatible)?
        } else {
            if v["span"] != 604800 {
                return Err(incompatible());
            }
            core::validate(&v)?
        };
        if !all && self.slots.is_empty() {
            self.since = Some(Instant::now());
            self.slots.push(Slot {
                home: home.into(),
                name: String::new(),
                pending: None,
                answered: false,
            });
        }
        let slot = self
            .slots
            .iter_mut()
            .find(|s| s.home == home)
            .ok_or_else(incompatible)?;
        if !texts {
            crate::top::without_texts(&mut v)
        }
        slot.pending = Some(if hide { Value::Null } else { v });
        slot.answered = true;
        Ok(())
    }
}

#[derive(Default)]
struct Shared {
    buffer: Mutex<Buffer>,
    cancel: AtomicBool,
    warning: AtomicBool,
}

pub struct Live {
    shared: Arc<Shared>,
    reader: Option<JoinHandle<()>>,
    raw: Vec<Value>,
    span: i64,
}

impl Live {
    pub fn start(all: bool, texts: bool) -> Result<Self> {
        let mut cmd = core::state()?;
        if all {
            cmd.arg("--all");
        }
        cmd.arg("--stream");
        if texts {
            cmd.arg("--work");
        }
        cmd.args(["--span", "7d"]);
        let child = Producer::start(&mut cmd)?;
        let shared = Arc::new(Shared::default());
        let producer = shared.clone();
        let reader = crate::screen::beside(move || {
            let mut line = Vec::new();
            let result = child.pump(
                || producer.cancel.load(Ordering::Relaxed),
                |chunk| {
                    for piece in chunk.split_inclusive(|b| *b == b'\n') {
                        line.extend_from_slice(piece);
                        if line.last() == Some(&b'\n') {
                            let v = serde_json::from_slice(&line).map_err(|_| incompatible())?;
                            line.clear();
                            producer.buffer.lock().unwrap().accept(v, all, texts)?;
                        }
                    }
                    Ok(())
                },
                || producer.warning.store(true, Ordering::Relaxed),
            );
            let error = match result {
                Err(e) => e,
                Ok(0) => Error(1, "unexpected end of pefleet state stream".into()),
                Ok(code) => Error(
                    code,
                    "pefleet state failed. Check queue availability and support for --stream."
                        .into(),
                ),
            };
            producer.buffer.lock().unwrap().failure = Some(error);
        });
        Ok(Self {
            shared,
            reader: Some(reader),
            raw: Vec::new(),
            span: 0,
        })
    }

    pub fn warning(&self) -> bool {
        self.shared.warning.load(Ordering::Relaxed)
    }

    /// Null marks a hidden slot. None leaves that slot untouched.
    pub fn updates(&mut self, span: i64) -> Result<Vec<Option<Value>>> {
        let mut b = self.shared.buffer.lock().map_err(|_| incompatible())?;
        if let Some(err) = b.failure.take() {
            return Err(err);
        }
        if self.reader.as_ref().is_some_and(|r| r.is_finished()) {
            return Err(incompatible());
        }
        if b.since.is_none_or(|t| {
            t.elapsed() < Duration::from_secs(3) && b.slots.iter().any(|s| !s.answered)
        }) {
            return Ok(vec![]);
        }
        let initial = self.raw.is_empty();
        let pending: Vec<_> = b
            .slots
            .iter_mut()
            .map(|slot| {
                slot.pending.take().or_else(|| {
                    initial.then(|| {
                        json!({"as_of":crate::top::real_time(),"goals":[],
                "queue":{"name":slot.name,"home":slot.home,"problem":"no answer yet"}})
                    })
                })
            })
            .collect();
        drop(b);
        self.raw.resize(pending.len(), Value::Null);
        let changed = self.span != span;
        self.span = span;
        Ok(pending
            .into_iter()
            .zip(&mut self.raw)
            .map(|(next, raw)| {
                if let Some(next) = next {
                    *raw = next
                } else if !changed {
                    return None;
                }
                Some(project(raw.clone(), span))
            })
            .collect())
    }
}

fn project(mut v: Value, span: i64) -> Value {
    if let Some(now) = v["as_of"].as_i64() {
        if let Some(trace) = v["trace"].as_array_mut() {
            trace.retain(|s| {
                s["to"]
                    .as_i64()
                    .is_none_or(|to| to > now.saturating_sub(span))
            })
        }
        if let Some(done) = v["done"].as_array_mut() {
            done.retain(|s| {
                s["at"]
                    .as_i64()
                    .is_some_and(|at| at >= now.saturating_sub(span.max(86400)))
            })
        }
        v["span"] = span.into();
    }
    v
}

impl Drop for Live {
    fn drop(&mut self) {
        self.shared.cancel.store(true, Ordering::Relaxed);
        if let Some(handle) = self.reader.take() {
            let _ = handle.join();
        }
        if self.warning() {
            core::warning()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(home: &str) -> Value {
        json!({"as_of":100000,"span":604800,"queue":{"home":home,"name":"app","problem":null},
            "goals":[{"doing":{"text":"secret"}}],"wire":[{"text":"secret"}]})
    }

    #[test]
    fn windows_match_the_public_producers_inclusive_and_exclusive_bounds() {
        let mut s = sample("/a");
        s["trace"] = json!([{"to":96400},{"to":96401},{"to":null}]);
        s["done"] = json!([{"at":13599},{"at":13600}]);
        let hour = project(s.clone(), 3600);
        assert_eq!(hour["span"], 3600);
        assert_eq!(hour["trace"], json!([{"to":96401},{"to":null}]));
        assert_eq!(hour["done"], json!([{"at":13600}]));
        assert_eq!(project(s.clone(), 604800), s);
    }

    #[test]
    fn independent_slots_preserve_order_and_redact_each_update() {
        let mut b = Buffer::default();
        let roster = json!({"stream":"queues","queues":[{"home":"/a","name":"app"},{"home":"/b","name":"app"}]});
        b.accept(roster, true, false).unwrap();
        b.accept(sample("/b"), true, false).unwrap();
        b.accept(sample("/b"), true, false).unwrap();
        assert!(b.slots[0].pending.is_none());
        assert!(
            !b.slots[1]
                .pending
                .as_ref()
                .unwrap()
                .to_string()
                .contains("secret")
        );
        b.accept(json!({"stream":"hide","home":"/b"}), true, false)
            .unwrap();
        assert_eq!(b.slots[1].pending, Some(Value::Null));
        b.accept(sample("/b"), true, true).unwrap();
        assert_eq!(b.slots[1].pending, Some(sample("/b")));
        assert!(b.accept(sample("/c"), true, false).is_err());
    }

    #[test]
    fn reject_ambiguous_streams() {
        let mut b = Buffer::default();
        assert!(b.accept(sample("/a"), true, false).is_err());
        b.accept(sample("/a"), false, false).unwrap();
        assert!(b.accept(sample("/b"), false, false).is_err());
        assert!(
            b.accept(json!({"stream":"hide","home":"/a"}), false, false)
                .is_err()
        );
        let home = json!({"home":"/a","name":"app"});
        let mut b = Buffer::default();
        assert!(
            b.accept(json!({"stream":"queues","queues":[home,home]}), true, false)
                .is_err()
        );
    }
}
