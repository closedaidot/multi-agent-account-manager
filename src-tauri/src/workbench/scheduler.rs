use super::manifest::{Event, Manifest};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Default)]
pub(super) struct Scheduler(BTreeMap<(String, String), Slot>);

struct Slot {
    interval: Option<Duration>,
    next: Option<Instant>,
    paused: bool,
    runs: u64,
    last_ms: Option<u64>,
    error: Option<String>,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

impl Scheduler {
    pub fn remove(&mut self, id: &str) {
        self.0.retain(|(owner, _), _| owner != id);
    }
    pub fn arm(&mut self, m: &Manifest, paused: &std::collections::BTreeSet<String>) {
        self.remove(&m.id);
        for t in &m.contributes.tasks {
            let interval = t.interval_seconds.map(|n| Duration::from_secs(n.into()));
            self.0.insert(
                (m.id.clone(), t.id.clone()),
                Slot {
                    interval,
                    next: interval.map(|d| Instant::now() + d),
                    paused: paused.contains(&t.id),
                    runs: 0,
                    last_ms: None,
                    error: None,
                },
            );
        }
    }
    fn get(&mut self, id: &str, task: &str) -> Result<&mut Slot, String> {
        self.0
            .get_mut(&(id.into(), task.into()))
            .ok_or_else(|| "任务未声明或已停用".into())
    }
    pub fn schedule(&mut self, id: &str, task: &str, delay: Option<u32>) -> Result<Value, String> {
        if delay.is_some_and(|n| !(1..=604800).contains(&n)) {
            return Err("延时应在 1 秒至 7 天之间".into());
        }
        let slot = self.get(id, task)?;
        if slot.paused {
            return Err("用户已暂停任务".into());
        }
        slot.next = delay.map(|n| Instant::now() + Duration::from_secs(n.into()));
        Ok(Value::Null)
    }
    pub fn pause(&mut self, id: &str, task: &str, paused: bool) -> Result<(), String> {
        let s = self.get(id, task)?;
        s.paused = paused;
        s.next = s.interval.map(|d| Instant::now() + d);
        Ok(())
    }
    pub fn matching(&self, m: &Manifest, event: Event) -> Vec<String> {
        m.contributes
            .tasks
            .iter()
            .filter(|t| {
                t.events.contains(&event)
                    && self
                        .0
                        .get(&(m.id.clone(), t.id.clone()))
                        .is_some_and(|s| !s.paused)
            })
            .map(|t| t.id.clone())
            .collect()
    }
    pub fn due(&self, at: Instant) -> Vec<(String, String)> {
        // Oldest deadline first, including when several tasks overrun their interval.
        let mut due = self
            .0
            .iter()
            .filter_map(|(key, slot)| {
                let deadline = slot.next?;
                (!slot.paused && deadline <= at).then_some((deadline, key.clone()))
            })
            .collect::<Vec<_>>();
        due.sort_unstable();
        due.into_iter().map(|(_, key)| key).collect()
    }
    pub fn begin(&mut self, id: &str, task: &str, timed: bool) -> Result<(), String> {
        let slot = self.get(id, task)?;
        if slot.paused {
            return Err("用户已暂停任务".into());
        }
        if timed {
            slot.next = slot.interval.map(|d| Instant::now() + d);
        }
        slot.runs += 1;
        slot.last_ms = Some(now_ms());
        Ok(())
    }
    pub fn finish(&mut self, id: &str, task: &str, error: Option<String>) {
        if let Ok(slot) = self.get(id, task) {
            slot.error = error.map(|e| e.chars().take(256).collect());
        }
    }
    pub fn list(&self, id: &str) -> Vec<Value> {
        self.0.iter().filter(|((owner,_),_)|owner==id).map(|((_,key),s)|json!({
            "id":key,"paused":s.paused,"runs":s.runs,"lastMs":s.last_ms,"error":s.error,
            "nextMs":s.next.filter(|_|!s.paused).map(|n|now_ms()+n.saturating_duration_since(Instant::now()).as_millis() as u64)
        })).collect()
    }
}
