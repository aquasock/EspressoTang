use super::task::Tid;
use super::Scheduler;

/// Take the ready task with the highest priority, the longest waiting first.
pub(super) fn next_ready(sched: &mut Scheduler) -> Option<Tid> {
    let mut best_idx = None;
    let mut highest_prio = 0u8;

    for (i, &tid) in sched.ready.iter().enumerate() {
        if let Some(t) = sched.tasks.get(&tid) {
            if best_idx.is_none() || t.priority > highest_prio {
                highest_prio = t.priority;
                best_idx = Some(i);
            }
        }
    }

    best_idx.map(|i| sched.ready.remove(i))
}
