use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

impl Repeat {
    pub fn cycle(self) -> Self {
        match self {
            Self::Off => Self::All,
            Self::All => Self::One,
            Self::One => Self::Off,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueItem {
    pub id: Uuid,
    pub track: Uuid,
    inserted: bool,
}

impl QueueItem {
    fn new(track: Uuid, inserted: bool) -> Self {
        Self {
            id: Uuid::new_v4(),
            track,
            inserted,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(from = "SavedQueue")]
pub struct Queue {
    items: Vec<QueueItem>,
    original: Vec<Uuid>,
    cursor: usize,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub context: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct SavedQueue {
    items: Vec<QueueItem>,
    original: Vec<Uuid>,
    cursor: usize,
    shuffle: bool,
    repeat: Repeat,
    context: String,
}

impl From<SavedQueue> for Queue {
    fn from(mut saved: SavedQueue) -> Self {
        let mut ids = std::collections::HashSet::new();
        for item in &mut saved.items {
            while !ids.insert(item.id) {
                item.id = Uuid::new_v4();
            }
        }
        saved.original.retain(|id| ids.remove(id));
        saved.original.extend(
            saved
                .items
                .iter()
                .filter(|i| ids.contains(&i.id))
                .map(|i| i.id),
        );
        Self {
            cursor: saved.cursor.min(saved.items.len().saturating_sub(1)),
            items: saved.items,
            original: saved.original,
            shuffle: saved.shuffle,
            repeat: saved.repeat,
            context: saved.context,
        }
    }
}

impl Queue {
    pub fn items(&self) -> &[QueueItem] {
        &self.items
    }
    pub fn cursor(&self) -> usize {
        self.cursor
    }
    pub fn replace_track(&mut self, old: Uuid, new: Uuid) {
        for item in &mut self.items {
            if item.track == old {
                item.track = new;
            }
        }
    }
    pub fn current(&self) -> Option<QueueItem> {
        self.items.get(self.cursor).copied()
    }
    pub fn replace(&mut self, tracks: &[Uuid], start: usize, shuffle: bool, context: String) {
        self.items = tracks.iter().map(|&id| QueueItem::new(id, false)).collect();
        self.original = self.items.iter().map(|i| i.id).collect();
        self.cursor = start.min(self.items.len().saturating_sub(1));
        self.shuffle = shuffle;
        self.context = context;
        if shuffle && !self.items.is_empty() {
            self.items.swap(0, self.cursor);
            self.cursor = 0;
            self.items[1..].shuffle(&mut rand::rng());
        }
    }
    pub fn set_shuffle(&mut self, enabled: bool) {
        if self.shuffle == enabled {
            return;
        }
        self.shuffle = enabled;
        let Some(current) = self.current() else {
            return;
        };
        if enabled {
            let first_regular = self.items[self.cursor + 1..]
                .iter()
                .take_while(|it| it.inserted)
                .count()
                + self.cursor
                + 1;
            self.items[first_regular..].shuffle(&mut rand::rng());
        } else {
            let positions: std::collections::HashMap<_, _> = self
                .original
                .iter()
                .enumerate()
                .map(|(n, &id)| (id, n))
                .collect();
            self.items
                .sort_by_key(|i| positions.get(&i.id).copied().unwrap_or(usize::MAX));
            self.cursor = self
                .items
                .iter()
                .position(|i| i.id == current.id)
                .unwrap_or(0);
        }
    }
    pub fn add(&mut self, tracks: &[Uuid], next: bool) {
        let mut at = self.items.len();
        if next && self.current().is_some() {
            at = self.cursor + 1;
            while self.items.get(at).is_some_and(|item| item.inserted) {
                at += 1;
            }
        }
        let original_at = if next && at > 0 {
            self.original
                .iter()
                .position(|&id| id == self.items[at - 1].id)
                .map_or(self.original.len(), |i| i + 1)
        } else {
            self.original.len()
        };
        let new: Vec<_> = tracks.iter().map(|&id| QueueItem::new(id, next)).collect();
        self.original
            .splice(original_at..original_at, new.iter().map(|i| i.id));
        self.items.splice(at..at, new);
    }
    pub fn jump(&mut self, index: usize) -> bool {
        if index >= self.items.len() {
            return false;
        }
        self.cursor = index;
        true
    }
    pub fn next_index(&self, automatic: bool) -> Option<usize> {
        self.current()?;
        if automatic && self.repeat == Repeat::One {
            return Some(self.cursor);
        }
        if self.cursor + 1 < self.items.len() {
            return Some(self.cursor + 1);
        }
        (self.repeat == Repeat::All).then_some(0)
    }
    pub fn advance(&mut self, automatic: bool) -> bool {
        if let Some(next) = self.next_index(automatic) {
            self.cursor = next;
            true
        } else {
            false
        }
    }
    pub fn previous(&mut self, position_ms: u64) -> bool {
        if self.current().is_none() {
            return false;
        }
        if position_ms <= 3000 {
            if self.cursor > 0 {
                self.cursor -= 1;
            } else if self.repeat == Repeat::All {
                self.cursor = self.items.len() - 1;
            }
        }
        true
    }
    pub fn clear_upcoming(&mut self) {
        self.items.truncate(self.cursor + 1);
        let kept: std::collections::HashSet<_> = self.items.iter().map(|i| i.id).collect();
        self.original.retain(|id| kept.contains(id));
    }
    pub fn remove(&mut self, index: usize) {
        if index <= self.cursor || index >= self.items.len() {
            return;
        }
        let item = self.items.remove(index);
        self.original.retain(|&id| id != item.id);
    }
    pub fn move_item(&mut self, from: usize, to: usize) {
        if from <= self.cursor
            || to <= self.cursor
            || from >= self.items.len()
            || to >= self.items.len()
            || from == to
        {
            return;
        }
        let item = self.items.remove(from);
        self.items.insert(to, item);
        self.original.retain(|id| *id != item.id);
        let at = self
            .original
            .iter()
            .position(|&id| id == self.items[to - 1].id)
            .map_or(self.original.len(), |i| i + 1);
        self.original.insert(at, item.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn damaged_snapshot_keeps_tracks_and_recovers_occurrence_order() {
        let track = Uuid::new_v4();
        let id = Uuid::new_v4();
        let mut q: Queue = serde_json::from_value(serde_json::json!({
            "items":[{"track":track,"id":id,"inserted":false},{"track":track,"id":id,"inserted":false}],
            "original":[Uuid::new_v4(),id,id],"cursor":usize::MAX,"shuffle":true
        })).unwrap();
        assert_eq!(q.cursor(), 1);
        assert_ne!(q.items()[0].id, q.items()[1].id);
        q.set_shuffle(false);
        q.jump(0);
        q.add(&[track], true);
        q.move_item(2, 1);
        let new = Uuid::new_v4();
        q.replace_track(track, new);
        assert!(q.items().iter().all(|item| item.track == new));
        q.clear_upcoming();
        assert_eq!(q.items().len(), 1);
    }

    #[test]
    fn context_insertion_shuffle_repeat_and_duplicate_occurrences() {
        let t: Vec<_> = (0..6).map(|_| Uuid::new_v4()).collect();
        let mut q = Queue::default();
        assert!(!q.advance(true));
        q.replace(&t[..3], 1, false, "album".into());
        let current = q.current();
        q.add(&[t[3]], true);
        q.add(&[t[4]], true);
        q.add(&[t[0]], false);
        let ids = |q: &Queue| q.items.iter().map(|i| i.track).collect::<Vec<_>>();
        assert_eq!(ids(&q), [t[0], t[1], t[3], t[4], t[2], t[0]]);
        assert_ne!(q.items[0].id, q.items[5].id);
        q.set_shuffle(true);
        assert_eq!(q.current(), current);
        q.set_shuffle(false);
        assert_eq!(q.current(), current);
        assert_eq!(ids(&q), [t[0], t[1], t[3], t[4], t[2], t[0]]);
        q.move_item(3, 2);
        q.remove(3);
        assert_eq!(ids(&q), [t[0], t[1], t[4], t[2], t[0]]);
        q.jump(4);
        assert!(!q.advance(true));
        q.repeat = Repeat::All;
        assert!(q.advance(true));
        assert_eq!(q.cursor, 0);
        q.previous(0);
        assert_eq!(q.cursor, 4);
        q.previous(3001);
        assert_eq!(q.cursor, 4);
        q.previous(3000);
        assert_eq!(q.cursor, 3);
        q.repeat = Repeat::One;
        q.advance(true);
        assert_eq!(q.cursor, 3);
        q.advance(false);
        assert_eq!(q.cursor, 4);
        q.jump(1);
        q.clear_upcoming();
        assert_eq!(ids(&q), [t[0], t[1]]);
        q.replace(&t, 3, true, String::new());
        assert_eq!(q.cursor, 0);
        assert_eq!(q.current().unwrap().track, t[3]);
    }
}
