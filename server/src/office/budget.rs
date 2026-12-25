//! What reading one file may cost: the memory its parts take, the size of the answer, the time.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Map, Value};

use super::Refused;

/// The bounds on one file. With the bytes of the part being read (`PART_MAX`) they add up to less
/// than 750 MB. Of 549 real documents none took more than 20 MB of `output`, 80 MB of `memory` and
/// a second; a thousand pages of text take most of `output`.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// The answer, as `weigh` counts it: over 1 KB for a run of text, and a text eight times its
    /// bytes, so there are never more than 32 MB of text in it (64 MB of JSON where every letter is
    /// a quote, 192 MB where it is a control character). When this is spent the answer ends there
    /// and says it is shown in part.
    pub output: usize,
    /// Bytes of the parts once read: the trees of XML, or a workbook's cells.
    pub memory: usize,
    pub time: Duration,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits { output: 256 << 20, memory: 384 << 20, time: Duration::from_secs(20) }
    }
}

/// Set when nobody waits for the answer any more; the reading ends soon after.
pub type Stop = Arc<AtomicBool>;

#[derive(Clone)]
pub struct Clock {
    until: Instant,
    stop: Stop,
}

impl Clock {
    pub fn new(limits: &Limits, stop: Stop) -> Clock {
        Clock { until: Instant::now() + limits.time, stop }
    }

    pub fn over(&self) -> bool {
        self.stop.load(Ordering::Relaxed) || Instant::now() >= self.until
    }
}

/// The memory all the parts of a file may take together.
pub struct Memory {
    pub used: usize,
    limit: usize,
    work: usize,
    pub clock: Clock,
}

impl Memory {
    pub fn new(limits: &Limits, clock: Clock) -> Memory {
        Memory { used: 0, limit: limits.memory, work: 0, clock }
    }

    pub fn hold(&mut self, bytes: usize) -> Result<(), Refused> {
        self.used = self.used.saturating_add(bytes);
        if self.used > self.limit {
            return Err(Refused::TooLarge);
        }
        Ok(())
    }

    /// Counts work done, and looks at the clock now and then.
    pub fn step(&mut self, work: usize) -> Result<(), Refused> {
        self.work += work;
        if self.work >= 1024 {
            self.work = 0;
            if self.clock.over() {
                return Err(Refused::TooLarge);
            }
        }
        Ok(())
    }
}

/// The one budget everything in an answer is charged to. Once it or the time is spent nothing
/// more goes in.
pub struct Budget {
    pub used: usize,
    limit: usize,
    spent: bool,
    partial: bool,
    clock: Clock,
}

impl Budget {
    pub fn new(limits: &Limits, clock: Clock) -> Budget {
        Budget { used: 0, limit: limits.output, spent: false, partial: false, clock }
    }

    /// Whether there is more to read; asked before every paragraph, run, shape and cell.
    pub fn goes_on(&mut self) -> bool {
        if !self.spent && self.clock.over() {
            self.spend_all();
        }
        !self.spent
    }

    pub fn charge(&mut self, bytes: usize) -> bool {
        if bytes > self.limit - self.used {
            self.spend_all();
        } else if !self.spent {
            self.used += bytes;
        }
        !self.spent
    }

    /// Puts a value in the answer if there is room for it.
    pub fn put(&mut self, out: &mut Vec<Value>, value: Value) -> bool {
        let fits = self.charge(weigh(&value));
        if fits {
            out.push(value);
        }
        fits
    }

    fn spend_all(&mut self) {
        self.spent = true;
        self.partial = true;
    }

    /// Something was left out, though the answer goes on.
    pub fn cut(&mut self) {
        self.partial = true;
    }

    /// Whether the page has to say the document is shown in part.
    pub fn partial(&self) -> bool {
        self.partial
    }
}

/// A place in a list, which may hold twice what is in it while it grows.
const PLACE: usize = 2 * std::mem::size_of::<Value>();
/// One node of the tree an object is: room for eleven keys and values.
const BRANCH: usize = 11 * (std::mem::size_of::<String>() + std::mem::size_of::<Value>()) + 32;
/// The least the allocator gives.
const PIECE: usize = 32;

/// The bytes a value takes while it is held, a text eight times over. Its JSON is never longer.
pub fn weigh(value: &Value) -> usize {
    PLACE + inside(value)
}

/// What a value takes beside its own place.
fn inside(value: &Value) -> usize {
    match value {
        Value::String(s) => text(s),
        Value::Array(items) => PIECE + items.iter().map(weigh).sum::<usize>(),
        Value::Object(map) => object(map),
        _ => 0,
    }
}

pub fn object(map: &Map<String, Value>) -> usize {
    let branches = 1 + map.len() / 12 * 2;
    branches * BRANCH + map.iter().map(|(key, value)| text(key) + inside(value)).sum::<usize>()
}

/// A text is held, written as JSON (up to six bytes for one), sent, and laid out by the page.
pub fn text(s: &str) -> usize {
    PIECE + 8 * s.len()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use serde_json::json;

    #[test]
    fn the_weight_of_a_value_is_never_less_than_its_json() {
        for value in [
            json!(null),
            json!(-1.234_567_890_123_456_7e-300),
            json!("\u{1}\u{2}\"\\\n가"),
            json!([[], [true, false], {}]),
            json!({"k": "br"}),
            json!({"text": "x".repeat(5000), "n": [1, 2, 3], "o": {"\u{1}": 1}}),
        ] {
            let json = serde_json::to_vec(&value).unwrap().len();
            assert!(weigh(&value) >= json, "{json} bytes of {value} weigh {}", weigh(&value));
        }
    }

    #[test]
    fn nothing_goes_in_once_the_budget_or_the_time_is_spent() {
        let limits = Limits { output: 1000, ..Limits::default() };
        let mut budget = Budget::new(&limits, Clock::new(&limits, Stop::default()));
        let mut out = Vec::new();
        assert!(budget.put(&mut out, json!("short")));
        assert!(!budget.put(&mut out, json!("x".repeat(1000))) && !budget.goes_on() && budget.partial());
        assert!(!budget.put(&mut out, json!("short")), "a small value after the one that did not fit");
        assert_eq!(out.len(), 1);

        let stop = Stop::default();
        let mut budget = Budget::new(&limits, Clock::new(&limits, stop.clone()));
        assert!(budget.goes_on());
        stop.store(true, Ordering::Relaxed);
        assert!(!budget.goes_on() && budget.partial());
    }
}
