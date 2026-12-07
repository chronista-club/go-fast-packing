//! hostの世代と実行中turnを管理する。古いhostの終端で新しいturnを解放しない。
use std::collections::HashMap;
#[derive(Default)]
pub struct TurnTracking {
    hosts: HashMap<String, (u64, bool)>,
    next: u64,
}
impl TurnTracking {
    pub fn replace_host(&mut self, project: &str) -> u64 {
        self.next += 1;
        self.hosts.insert(project.into(), (self.next, false));
        self.next
    }
    pub fn retire_host(&mut self, project: &str) {
        self.hosts.remove(project);
    }
    pub fn is_current(&self, project: &str, generation: u64) -> bool {
        self.hosts
            .get(project)
            .is_some_and(|(g, _)| *g == generation)
    }
    pub fn generation(&self, project: &str) -> Option<u64> {
        self.hosts.get(project).map(|(g, _)| *g)
    }
    pub fn is_busy(&self, project: &str) -> bool {
        self.hosts.get(project).is_some_and(|(_, b)| *b)
    }
    pub fn begin(&mut self, project: &str) -> bool {
        if let Some((_, busy)) = self.hosts.get_mut(project) {
            if *busy {
                return false;
            }
            *busy = true;
            return true;
        }
        false
    }
    pub fn finish(&mut self, project: &str, generation: u64) {
        if let Some((g, busy)) = self.hosts.get_mut(project)
            && *g == generation
        {
            *busy = false;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failed_replacement_does_not_leave_retired_host_current() {
        let mut state = TurnTracking::default();
        let old = state.replace_host("p");
        state.retire_host("p");
        // 次のhostのspawnが失敗しても旧hostの通知を採用しない。
        assert!(!state.is_current("p", old));
        assert!(!state.begin("p"));
    }

    #[test]
    fn running_turn_rejects_another_submit() {
        let mut state = TurnTracking::default();
        let generation = state.replace_host("p");
        assert!(state.begin("p"));
        assert!(!state.begin("p"));
        state.finish("p", generation);
        assert!(state.begin("p"));
    }
    #[test]
    fn retired_host_cannot_finish_the_replacement_turn() {
        let mut state = TurnTracking::default();
        let old = state.replace_host("p");
        let current = state.replace_host("p");
        assert!(state.begin("p"));
        state.finish("p", old);
        assert!(state.is_busy("p"));
        state.finish("p", current);
        assert!(!state.is_busy("p"));
    }
}
