use std::num::NonZeroU32;

/// A handle to a value in an [`Arena`].
///
/// The generation makes a handle to a removed value stay invalid even after
/// its slot is reused, instead of silently pointing at the new occupant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NodeId {
    index: u32,
    generation: NonZeroU32,
}

impl NodeId {
    /// The slot index, for side tables that store per-node data outside the
    /// arena. It is only unique among live nodes; pair it with the id itself
    /// when staleness matters.
    pub fn index(self) -> u32 {
        self.index
    }

    /// The id as one number, `index | generation << 32`: the internal form
    /// of p1-contract §2, as plain data for messages. The C-ABI mixes it
    /// with a per-app key (M3); the host never reads the bits.
    pub fn to_bits(self) -> u64 {
        u64::from(self.index) | (u64::from(self.generation.get()) << 32)
    }

    /// The id a [`NodeId::to_bits`] number stands for, or `None` if no id
    /// has that form (a generation of 0). Whether it names a live node is
    /// for the arena to say.
    pub fn from_bits(bits: u64) -> Option<Self> {
        Some(Self {
            index: bits as u32,
            generation: NonZeroU32::new((bits >> 32) as u32)?,
        })
    }
}

struct Slot<T> {
    generation: NonZeroU32,
    value: Option<T>,
}

/// Contiguous storage addressed by [`NodeId`].
pub struct Arena<T> {
    slots: Vec<Slot<T>>,
    free: Vec<u32>,
}

impl<T> Default for Arena<T> {
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            free: Vec::new(),
        }
    }
}

impl<T> Arena<T> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, value: T) -> NodeId {
        if let Some(index) = self.free.pop() {
            let slot = &mut self.slots[index as usize];
            slot.value = Some(value);
            return NodeId {
                index,
                generation: slot.generation,
            };
        }
        let index = u32::try_from(self.slots.len()).expect("arena holds at most u32::MAX values");
        if self.slots.len() == self.slots.capacity() {
            // A Vec doubles: the page of 10 000 cards (some 90 000 nodes)
            // held 131 072 slots of 120 bytes, 5 MB of them empty (M5.13).
            // A quarter more at a time copies the slots more often, still
            // a bounded number of times each.
            self.slots.reserve_exact(self.slots.len() / 4 + MIN_GROWTH);
        }
        let generation = NonZeroU32::MIN;
        self.slots.push(Slot {
            generation,
            value: Some(value),
        });
        NodeId { index, generation }
    }

    pub fn remove(&mut self, id: NodeId) -> Option<T> {
        let slot = self.slots.get_mut(id.index as usize)?;
        if slot.generation != id.generation {
            return None;
        }
        let value = slot.value.take()?;
        // A wrapped generation would make a stale NodeId valid again, so an
        // exhausted slot is retired instead of reused.
        if let Some(next) = slot.generation.checked_add(1) {
            slot.generation = next;
            self.free.push(id.index);
        }
        Some(value)
    }

    pub fn get(&self, id: NodeId) -> Option<&T> {
        let slot = self.slots.get(id.index as usize)?;
        if slot.generation != id.generation {
            return None;
        }
        slot.value.as_ref()
    }

    pub fn get_mut(&mut self, id: NodeId) -> Option<&mut T> {
        let slot = self.slots.get_mut(id.index as usize)?;
        if slot.generation != id.generation {
            return None;
        }
        slot.value.as_mut()
    }

    /// Remove every value but `keep`'s: each removed id goes stale, as
    /// [`Arena::remove`] makes it.
    pub fn remove_all_but(&mut self, keep: NodeId) {
        for index in 0..self.slots.len() {
            let slot = &self.slots[index];
            if index as u32 == keep.index || slot.value.is_none() {
                continue;
            }
            let id = NodeId {
                index: index as u32,
                generation: slot.generation,
            };
            self.remove(id);
        }
    }

    /// Number of slots ever allocated, live or not. Side tables indexed by
    /// [`NodeId::index`] need this many entries.
    pub fn capacity_hint(&self) -> usize {
        self.slots.len()
    }

    /// Give back the room made for slots no value has taken: after a
    /// parse, which grew the arena as it went.
    pub fn shrink_to_fit(&mut self) {
        self.slots.shrink_to_fit();
        self.free.shrink_to_fit();
    }

    /// How many slots there is room for.
    #[cfg(test)]
    pub(crate) fn room(&self) -> usize {
        self.slots.capacity()
    }
}

/// The fewest slots an arena grows by.
const MIN_GROWTH: usize = 64;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_arena_grows_by_a_quarter() {
        // Never more than a quarter (and the fewest slots it grows by)
        // empty, where a doubling Vec leaves up to half (M5.13).
        let mut arena = Arena::new();
        for value in 0..100_000u32 {
            arena.insert(value);
            let (len, room) = (arena.capacity_hint(), arena.room());
            assert!(
                room <= len + len / 4 + MIN_GROWTH,
                "{room} slots of room for {len}"
            );
        }
        arena.shrink_to_fit();
        assert_eq!(arena.room(), arena.capacity_hint());
    }

    #[test]
    fn an_id_survives_its_number_and_a_zero_generation_is_no_id() {
        let mut arena = Arena::new();
        arena.insert('a');
        let id = arena.insert('b');
        assert_eq!(NodeId::from_bits(id.to_bits()), Some(id));
        assert_eq!(id.to_bits() >> 32, 1, "generation in the high half");
        assert_eq!(id.to_bits() as u32, 1, "index in the low half");
        assert_eq!(NodeId::from_bits(7), None);
        assert_eq!(NodeId::from_bits(0), None);
    }

    #[test]
    fn inserted_value_can_be_read_back() {
        let mut arena = Arena::new();
        let id = arena.insert("a");
        assert_eq!(arena.get(id), Some(&"a"));
    }

    #[test]
    fn removed_value_is_gone() {
        let mut arena = Arena::new();
        let id = arena.insert("a");
        assert_eq!(arena.remove(id), Some("a"));
        assert_eq!(arena.get(id), None);
        assert_eq!(arena.remove(id), None);
    }

    #[test]
    fn reused_slot_gets_a_new_generation() {
        let mut arena = Arena::new();
        let old = arena.insert("a");
        arena.remove(old);
        let new = arena.insert("b");

        assert_eq!(new.index(), old.index());
        assert_ne!(new, old);
        assert_eq!(
            arena.get(old),
            None,
            "a stale id must not see the new occupant"
        );
        assert_eq!(arena.get(new), Some(&"b"));
    }

    #[test]
    fn exhausted_slot_is_retired() {
        let mut arena = Arena::new();
        let id = arena.insert("a");
        arena.slots[id.index as usize].generation = NonZeroU32::MAX;
        let id = NodeId {
            index: id.index,
            generation: NonZeroU32::MAX,
        };

        arena.remove(id);
        let next = arena.insert("b");

        assert_ne!(
            next.index(),
            id.index(),
            "a slot at u32::MAX must not be reused"
        );
        assert_eq!(arena.get(id), None);
    }

    #[test]
    fn optional_node_id_costs_no_extra_space() {
        assert_eq!(size_of::<NodeId>(), 8);
        assert_eq!(size_of::<Option<NodeId>>(), 8);
    }

    #[test]
    fn a_document_s_slot_holds_an_element_s_name_and_no_more() {
        // Every node takes a slot, text included: 120 bytes while a
        // doctype's three strings, a processing instruction's two and an
        // element's attributes and template contents sat in every one
        // (M5.13).
        assert!(
            size_of::<Slot<crate::Node>>() <= 88,
            "a slot is {} bytes",
            size_of::<Slot<crate::Node>>()
        );
    }
}
