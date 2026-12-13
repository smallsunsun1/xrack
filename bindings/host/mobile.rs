//! Mobile host protocols. No platform handles, thread policy, or filesystem I/O.
use serde::{Deserialize, Serialize};
use std::{collections::VecDeque, fmt::Write};

const LIMIT: usize = 128;

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq)]
pub struct Delivery {
    pub id: String,
    pub route: String,
}

pub fn valid_delivery(id: &str, route: &str) -> bool {
    fn valid(s: &str, limit: usize) -> bool {
        !s.trim().is_empty()
            && s.encode_utf16().count() <= limit
            && !s.chars().any(char::is_control)
    }
    valid(id, 256) && valid(route, 4096)
}

// Keep the on-device v1 schema. An absent file is distinct from malformed data.
#[derive(Default, Serialize, Deserialize)]
struct Inbox {
    pending: VecDeque<Delivery>,
    handled: VecDeque<String>,
}

pub enum InboxAction<'a> {
    Enqueue(&'a str, &'a str),
    Acknowledge(&'a str),
    Peek,
}

/// Return a replacement snapshot only after an accepted change. Peek returns
/// a single encoded delivery, never a replacement snapshot.
pub fn inbox(data: Option<&[u8]>, action: InboxAction<'_>) -> Result<Option<Vec<u8>>, String> {
    let invalid = || "Invalid XRack delivery inbox".to_string();
    let mut queue: Inbox = match data {
        None => Inbox::default(),
        Some(data) => serde_json::from_slice(data).map_err(|_| invalid())?,
    };
    if queue.pending.len() > LIMIT
        || queue.handled.len() > LIMIT
        || queue
            .pending
            .iter()
            .any(|d| !valid_delivery(&d.id, &d.route))
    {
        return Err(invalid());
    }
    match action {
        InboxAction::Enqueue(id, route) => {
            if !valid_delivery(id, route) {
                return Err("Invalid XRack delivery".into());
            }
            if queue.pending.iter().any(|d| d.id == id) || queue.handled.iter().any(|s| s == id) {
                return Ok(None);
            }
            if queue.pending.len() == LIMIT {
                return Err("XRack delivery inbox is full".into());
            }
            queue.pending.push_back(Delivery {
                id: id.into(),
                route: route.into(),
            });
        }
        InboxAction::Acknowledge(id) => {
            if queue.pending.front().is_none_or(|event| event.id != id) {
                return Ok(None);
            }
            queue.pending.pop_front();
            queue.handled.push_back(id.to_owned());
            if queue.handled.len() > LIMIT {
                queue.handled.pop_front();
            }
        }
        InboxAction::Peek => {
            return queue
                .pending
                .front()
                .map(serde_json::to_vec)
                .transpose()
                .map_err(|_| invalid());
        }
    }
    serde_json::to_vec(&queue).map(Some).map_err(|_| invalid())
}

/// Shared boundary for the mobile SDKs. Only a missing ID denotes a peek.
pub fn delivery_update(
    data: Option<&[u8]>,
    id: Option<&str>,
    route: Option<&str>,
) -> Result<Option<Vec<u8>>, String> {
    let action = match (id, route) {
        (Some(id), Some(route)) => InboxAction::Enqueue(id, route),
        (Some(id), None) => InboxAction::Acknowledge(id),
        (None, None) => InboxAction::Peek,
        (None, Some(_)) => return Err("Expected a delivery ID".into()),
    };
    inbox(data, action)
}

/// Hosts fill a flat ring in their display callback, without calling through
/// JNI to record a sample. Each slot holds submitted, elapsed ns, then 8 stages.
pub struct FrameSamples<'a> {
    rows: &'a [[u64; 10]],
    first: usize,
}

impl<'a> FrameSamples<'a> {
    pub fn new(words: &'a [u64], written: u64) -> Result<Self, String> {
        let (rows, rest) = words.as_chunks::<10>();
        if !rest.is_empty() || !(1..=65536).contains(&rows.len()) {
            return Err("Invalid XRack profiler storage".into());
        }
        let count = written.min(rows.len() as u64) as usize;
        let first = if count < rows.len() {
            0
        } else {
            (written % rows.len() as u64) as usize
        };
        Ok(Self {
            rows: &rows[..count],
            first,
        })
    }

    pub fn csv(&self) -> String {
        let mut text = String::from(
            "submitted,total_ns,scene_ns,layout_ns,acquire_ns,paint_ns,encode_ns,submit_ns,present_ns,bridge_ns,host_ns\n",
        );
        for row in self.rows[self.first..]
            .iter()
            .chain(&self.rows[..self.first])
        {
            let mut remaining = row[1];
            let _ = write!(text, "{},{}", row[0], row[1]);
            for &value in &row[2..] {
                remaining = remaining.saturating_sub(value);
                let _ = write!(text, ",{value}");
            }
            let _ = writeln!(text, ",{remaining}");
        }
        text
    }

    /// Number of samples, submissions, over-budget frames, then nearest-rank
    /// P50, P95 and maximum in ms. Include unsubmitted host callbacks.
    pub fn summary(&self, budget_ms: f64) -> Result<[f64; 6], String> {
        if !(budget_ms > 0.0 && budget_ms.is_finite()) {
            return Err("Invalid frame budget".into());
        }
        let mut times: Vec<_> = self.rows.iter().map(|r| r[1]).collect();
        times.sort_unstable();
        let ms = |n: u64| n as f64 / 1_000_000.0;
        let rank = |p: usize| {
            ms(times
                .get((times.len() * p).saturating_sub(1) / 100)
                .copied()
                .unwrap_or_default())
        };
        Ok([
            times.len() as f64,
            self.rows.iter().filter(|r| r[0] != 0).count() as f64,
            times.iter().filter(|&&n| ms(n) > budget_ms).count() as f64,
            rank(50),
            rank(95),
            rank(100),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use InboxAction::*;

    #[test]
    fn inbox_v1_preserves_pending_and_handles_only_the_head() {
        let old = br#"{"pending":[{"id":"first","route":"orders/7"}],"handled":["old"]}"#;
        let next = inbox(Some(old), Enqueue("second", "orders/8"))
            .unwrap()
            .unwrap();
        assert_eq!(inbox(Some(&next), Enqueue("old", "other")), Ok(None));
        assert_eq!(inbox(Some(&next), Enqueue("first", "other")), Ok(None));
        assert_eq!(inbox(Some(&next), Acknowledge("second")), Ok(None));
        let updated = inbox(Some(&next), Acknowledge("first")).unwrap().unwrap();
        assert_eq!(inbox(Some(&updated), Enqueue("first", "other")), Ok(None));
        let head = inbox(Some(&updated), Peek).unwrap().unwrap();
        assert_eq!(
            serde_json::from_slice::<Delivery>(&head).unwrap().id,
            "second"
        );
        assert!(inbox(Some(b""), Peek).is_err());
        assert_eq!(inbox(None, Peek), Ok(None));
    }

    #[test]
    fn bounded_fifo_rejects_overflow_and_expires_old_replay_ids() {
        let mut data = None;
        for n in 0..LIMIT {
            data = inbox(data.as_deref(), Enqueue(&n.to_string(), "orders/7")).unwrap();
        }
        assert!(inbox(data.as_deref(), Enqueue("overflow", "more")).is_err());
        assert_eq!(inbox(data.as_deref(), Enqueue("1", "again")), Ok(None));
        for n in 0..LIMIT {
            data = inbox(data.as_deref(), Acknowledge(&n.to_string())).unwrap();
        }
        assert_eq!(inbox(data.as_deref(), Enqueue("0", "old")), Ok(None));
        data = inbox(data.as_deref(), Enqueue("new", "ok")).unwrap();
        data = inbox(data.as_deref(), Acknowledge("new")).unwrap();
        assert!(
            inbox(data.as_deref(), Enqueue("0", "old"))
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn routing_validation_uses_utf16_units_and_rejects_control_characters() {
        assert!(valid_delivery(&"😀".repeat(128), &"x".repeat(4096)));
        assert!(!valid_delivery(&"😀".repeat(129), "ok"));
        assert!(!valid_delivery("  ", "ok"));
        assert!(!valid_delivery("yes", "bad\nroute"));
        assert!(!valid_delivery("ok", &"x".repeat(4097)));
        assert!(delivery_update(None, None, Some("bad")).is_err());
    }

    #[test]
    fn profile_exports_ring_in_order_and_computes_exclusive_residuals() {
        let mut ring = [0; 30];
        ring[..4].copy_from_slice(&[1, 3_000_000, 1_000_000, 1_000_000]);
        ring[11] = 1_000_000;
        ring[20..23].copy_from_slice(&[1, 2_000_000, 2_000_001]);
        let p = FrameSamples::new(&ring, 4).unwrap();
        assert_eq!(p.summary(2.0).unwrap(), [3.0, 2.0, 1.0, 2.0, 3.0, 3.0]);
        let csv = p.csv();
        let lines = csv.lines().collect::<Vec<_>>();
        assert_eq!(lines.len(), 4);
        assert!(lines[1].starts_with("0,1000000,"));
        assert!(lines[2].ends_with(",0"));
        assert!(lines[3].ends_with(",1000000"));
        let empty = FrameSamples::new(&ring, 0).unwrap();
        assert_eq!(empty.summary(1.0).unwrap(), [0.0; 6]);
        assert_eq!(empty.csv().lines().count(), 1);
        assert!(p.summary(f64::NAN).is_err());
        assert!(FrameSamples::new(&[0; 9], 1).is_err());
    }
}
