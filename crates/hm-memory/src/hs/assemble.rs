//! AssembleUIManager / ChoiceState / Entity, verified against the local
//! Assembly-CSharp metadata (SHA256 2408c5eae3d5ab083b8b290a7278147159e79a3c6e72e1d922ef44028ed16afb)
//! and HDT v1.59.8 `AssembleStateWatcher` / `GetAssembleChoice`; not yet
//! verified against a running game. No Unity calls or code injection: all
//! reads use the existing Mem interface.
//!
//! A read has three outcomes ([`AssembleRead`]). A state is a visible,
//! friendly, unconcealed UI whose candidates stayed consistent for the whole
//! walk. Neither state nor miss means the UI is closed, concealed or the
//! opponent's. A miss without a state is a structural or concurrent failure
//! and says nothing about whether the UI is shown. A broken hover chain only
//! drops `hovered`: the candidates are kept and `assemble:hover:<step>` rides
//! along as the miss.

use super::{looks_like_card_id, Reader};
use crate::mem::{Mem, PTR_SIZE};
use crate::mono::{self, ClassInfo, StaticSlot};
use crate::protocol::{AssembleEntity, AssembleHover, AssembleState};
use std::collections::HashSet;
use std::rc::Rc;

const MAX_CHOICES: i32 = 32;
const TAGS: [i32; 6] = [53, 50, 4572, 4573, 4694, 49];

/// Raised before the visibility gate: they describe the reader, not a shown UI.
const MISS_CLASS: &str = "assemble:class";
const MISS_INSTANCE_FIELD: &str = "assemble:instanceField";
/// The singleton slot could not be read; only a readable null means closed.
const MISS_INSTANCE: &str = "assemble:instance";
const MISS_VISIBILITY: &str = "assemble:visibility";
/// The UI moved while it was being walked; the next sample usually succeeds.
const MISS_CHANGED: &str = "assemble:changed";
const MISS_CHOICES_CHANGED: &str = "assemble:choicesChanged";
const MISS_HOVER_CHANGED: &str = "assemble:hover:changed";
/// The per-capture probe budget ran out; neither structural nor concurrent.
const MISS_BUDGET: &str = "assemble:budget";

/// [`Reader::read_assemble_full`]'s result, shaped like [`super::HoverRead`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AssembleRead {
    pub state: Option<AssembleState>,
    /// Why `state` is missing, or which hover step broke while it was kept.
    pub miss: Option<&'static str>,
}

/// A miss past the visibility gate means a friendly assembly UI may be on
/// screen, so sampling stays hot instead of letting the capture expire.
pub fn assemble_miss_while_shown(miss: &str) -> bool {
    ![
        MISS_CLASS,
        MISS_INSTANCE_FIELD,
        MISS_INSTANCE,
        MISS_VISIBILITY,
    ]
    .contains(&miss)
}

/// Folds the "changed while reading" misses into one kind, so alternating
/// race codes count as a single diagnostic.
pub fn assemble_miss_kind(miss: &str) -> &str {
    if [MISS_CHOICES_CHANGED, MISS_HOVER_CHANGED].contains(&miss) {
        MISS_CHANGED
    } else {
        miss
    }
}

/// Why one entity could not be read.
#[derive(Debug, Clone, Copy)]
enum EntityMiss {
    Budget,
    Unreadable,
}

impl EntityMiss {
    fn code(self, unreadable: &'static str) -> &'static str {
        match self {
            EntityMiss::Budget => MISS_BUDGET,
            EntityMiss::Unreadable => unreadable,
        }
    }
}

impl<M: Mem> Reader<'_, M> {
    /// The visible friendly assembly UI; see the module docs for the outcomes.
    pub fn read_assemble_full(&self) -> AssembleRead {
        self.assemble_read().unwrap_or_else(|miss| AssembleRead {
            state: None,
            miss: Some(miss),
        })
    }

    /// [`Reader::read_assemble_full`] without the hover diagnostic, for fixtures
    /// that only check the candidates. None means no visible friendly assembly
    /// UI; a structural failure is a diagnostic, never a partial list.
    #[cfg(any(test, feature = "test-support"))]
    pub fn read_assemble(&self) -> Result<Option<AssembleState>, &'static str> {
        self.assemble_read().map(|read| read.state)
    }

    fn assemble_read(&self) -> Result<AssembleRead, &'static str> {
        let ci = self.classes.get("AssembleUIManager").ok_or(MISS_CLASS)?;
        let manager = match mono::read_static_slot(self.mem, &ci, &self.off, "m_instance") {
            StaticSlot::NoStaticField => return Err(MISS_INSTANCE_FIELD),
            // runtimeInfo reads 0: the class is not initialised in this domain
            // yet, so no manager exists. Once it is, only a readable null slot
            // says the same; any unreadable step is a miss, not a closed UI.
            StaticSlot::Uninitialized | StaticSlot::Value(0) => {
                return Ok(AssembleRead::default());
            }
            StaticSlot::Unreadable => return Err(MISS_INSTANCE),
            StaticSlot::Value(manager) => manager,
        };
        if !self.assemble_visible(manager, &ci).ok_or(MISS_VISIBILITY)? {
            return Ok(AssembleRead::default());
        }
        let ptr = |name| mono::read_instance_ptr_nz(self.mem, manager, &ci, name);
        let state = ptr("m_cachedChoiceState").ok_or("assemble:state")?;
        let target = ptr("m_assembleTarget").ok_or("assemble:target")?;
        let state_ci = self
            .classes
            .class_of(self.mem, state, &self.off)
            .ok_or("assemble:stateClass")?;
        if !self
            .assemble_bool(state, &state_ci, "m_isFriendly")
            .ok_or("assemble:friendly")?
            || self
                .assemble_bool(state, &state_ci, "m_hideChoiceUI")
                .ok_or("assemble:hidden")?
        {
            return Ok(AssembleRead::default());
        }
        let choice_id = mono::read_instance_i32(self.mem, state, &state_ci, "m_choiceID")
            .filter(|id| *id > 0)
            .ok_or("assemble:choiceId")?;
        let source_entity_id =
            mono::read_instance_i32(self.mem, state, &state_ci, "m_sourceEntityId")
                .filter(|id| *id > 0)
                .ok_or("assemble:source")?;
        let list = mono::read_instance_ptr_nz(self.mem, state, &state_ci, "m_cards")
            .ok_or("assemble:cards")?;
        let (list_ci, array, count, version) = self.assemble_list(list).ok_or("assemble:list")?;
        let target_value = self
            .assemble_entity(target)
            .map_err(|m| m.code("assemble:targetEntity"))?;
        let mut choices = Vec::with_capacity(count as usize);
        let mut entities = Vec::with_capacity(count as usize);
        let mut seen = HashSet::new();
        for index in 0..count {
            let card = self
                .mem
                .read_ptr_nz(
                    array
                        .checked_add(PTR_SIZE * (4 + index as u64))
                        .ok_or("assemble:cardOffset")?,
                )
                .ok_or("assemble:card")?;
            let card_ci = self
                .classes
                .class_of(self.mem, card, &self.off)
                .ok_or("assemble:cardClass")?;
            let entity = mono::read_instance_ptr_nz(self.mem, card, &card_ci, "m_entity")
                .ok_or("assemble:entity")?;
            let value = self
                .assemble_entity(entity)
                .map_err(|m| m.code("assemble:choiceEntity"))?;
            if !seen.insert(value.entity_id)
                || value.entity_id == target_value.entity_id
                || value.controller != target_value.controller
                || (value.halves[0] == 1) == (value.halves[1] == 1)
                || (value.target_id > 0 && value.target_id != target_value.entity_id)
            {
                return Err("assemble:identity");
            }
            choices.push(value);
            entities.push(entity);
        }
        let selected = mono::read_instance_ptr(self.mem, manager, &ci, "m_currentAssembleChoice")
            .ok_or("assemble:selected")?;
        let selected_entity_id = if selected == 0 {
            None
        } else {
            let value = self
                .assemble_entity(selected)
                .map_err(|m| m.code("assemble:selectedEntity"))?;
            choices
                .iter()
                .find(|c| **c == value)
                .map(|c| c.entity_id)
                .ok_or("assemble:selectedIdentity")
                .map(Some)?
        };
        let (hovered, hover_miss) = match self.assemble_hover(manager, &ci, &choices) {
            Ok(hovered) => (hovered, None),
            Err(miss) => (None, Some(miss)),
        };
        for (entity, value) in entities.iter().zip(&choices) {
            if self
                .assemble_entity(*entity)
                .map_err(|m| m.code(MISS_CHOICES_CHANGED))?
                != *value
            {
                return Err(MISS_CHOICES_CHANGED);
            }
        }
        if selected != 0
            && Some(
                &self
                    .assemble_entity(selected)
                    .map_err(|m| m.code(MISS_CHOICES_CHANGED))?,
            ) != choices
                .iter()
                .find(|c| Some(c.entity_id) == selected_entity_id)
        {
            return Err(MISS_CHOICES_CHANGED);
        }
        // ReadProcessMemory is not an atomic UI snapshot. Check the UI identity,
        // list version and target again after walking every candidate.
        if ptr("m_cachedChoiceState") != Some(state)
            || ptr("m_assembleTarget") != Some(target)
            || mono::read_instance_ptr(self.mem, manager, &ci, "m_currentAssembleChoice")
                != Some(selected)
            || self.assemble_visible(manager, &ci) != Some(true)
            || self.assemble_bool(state, &state_ci, "m_isFriendly") != Some(true)
            || self.assemble_bool(state, &state_ci, "m_hideChoiceUI") != Some(false)
            || mono::read_instance_i32(self.mem, state, &state_ci, "m_choiceID") != Some(choice_id)
            || mono::read_instance_i32(self.mem, state, &state_ci, "m_sourceEntityId")
                != Some(source_entity_id)
            || mono::read_instance_ptr_nz(self.mem, state, &state_ci, "m_cards") != Some(list)
            || mono::read_instance_ptr_nz(self.mem, list, &list_ci, "_items") != Some(array)
            || mono::read_instance_i32(self.mem, list, &list_ci, "_size") != Some(count)
            || mono::read_instance_i32(self.mem, list, &list_ci, "_version") != Some(version)
            || self
                .assemble_entity(target)
                .map_err(|m| m.code(MISS_CHANGED))?
                != target_value
        {
            return Err(MISS_CHANGED);
        }
        Ok(AssembleRead {
            state: Some(AssembleState {
                choice_id,
                source_entity_id,
                target: target_value,
                choices,
                selected_entity_id,
                hovered,
            }),
            miss: hover_miss,
        })
    }

    fn assemble_visible(&self, obj: u64, ci: &ClassInfo) -> Option<bool> {
        Some(
            self.assemble_bool(obj, ci, "m_isShowingAssembleUI")?
                && !self.assemble_bool(obj, ci, "m_choicesConcealed")?
                && !self.assemble_bool(obj, ci, "m_isPerformingOutroSequence")?,
        )
    }

    fn assemble_bool(&self, obj: u64, ci: &ClassInfo, name: &str) -> Option<bool> {
        let f = ci.field(name)?;
        if f.is_static || f.offset < 0 || f.type_code != 0x02 {
            return None;
        }
        let mut value = [0];
        if !self
            .mem
            .read_into(obj.checked_add(f.offset as u64)?, &mut value)
        {
            return None;
        }
        match value[0] {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }

    fn assemble_list(&self, obj: u64) -> Option<(Rc<ClassInfo>, u64, i32, i32)> {
        let has = |ci: &ClassInfo| {
            ["_items", "_size", "_version"]
                .iter()
                .all(|f| ci.field(f).is_some())
        };
        let own = self.classes.class_of(self.mem, obj, &self.off)?;
        let ci = if has(&own) {
            own
        } else {
            let klass = self.mem.read_ptr_nz(self.mem.read_ptr_nz(obj)?)?;
            mono::generic_definition_where(self.mem, self.classes, klass, &self.off, has)?
        };
        let count = mono::read_instance_i32(self.mem, obj, &ci, "_size")?;
        let array = mono::read_instance_ptr_nz(self.mem, obj, &ci, "_items")?;
        let version = mono::read_instance_i32(self.mem, obj, &ci, "_version")?;
        if !(1..=MAX_CHOICES).contains(&count) || self.net_array_len(array)? < count {
            return None;
        }
        Some((ci, array, count, version))
    }

    pub(super) fn hover_entity(
        &self,
        obj: u64,
    ) -> Option<(Option<String>, crate::protocol::HoverEntity)> {
        let ci = self.classes.class_of(self.mem, obj, &self.off)?;
        let entity = mono::read_instance_ptr_nz(self.mem, obj, &ci, "m_entity");
        let entity_obj = entity.unwrap_or(obj);
        let ent_ci = self.classes.class_of(self.mem, entity_obj, &self.off)?;
        let card_ptr =
            mono::read_instance_ptr_nz(self.mem, entity_obj, &ent_ci, "m_cardIdInternal");
        let card_id = match card_ptr {
            Some(ptr) if self.mem.read_i32(ptr.wrapping_add(0x10)) == Some(0) => None,
            Some(ptr) => {
                let raw = mono::read_mono_string(self.mem, ptr)?;
                if looks_like_card_id(&raw) {
                    Some(raw)
                } else {
                    return None;
                }
            }
            None => None,
        };
        let tags = mono::read_instance_ptr_nz(self.mem, entity_obj, &ent_ci, "m_tags")?;
        let tags_ci = self.classes.class_of(self.mem, tags, &self.off)?;
        let dict = mono::read_instance_ptr_nz(self.mem, tags, &tags_ci, "m_values")?;
        let values = self.assemble_tags(dict).ok()?;
        let zone = (values[5] > 0).then_some(values[5]);
        if values[0] <= 0
            || values[1] <= 0
            || (card_id.is_none() && zone.is_none())
            || mono::read_instance_ptr_nz(self.mem, obj, &ci, "m_entity") != entity
            || mono::read_instance_ptr_nz(self.mem, entity_obj, &ent_ci, "m_tags") != Some(tags)
            || mono::read_instance_ptr_nz(self.mem, entity_obj, &ent_ci, "m_cardIdInternal")
                != card_ptr
        {
            return None;
        }
        Some((
            card_id,
            crate::protocol::HoverEntity {
                id: values[0],
                controller: values[1],
                zone,
            },
        ))
    }

    fn assemble_entity(&self, obj: u64) -> Result<AssembleEntity, EntityMiss> {
        use EntityMiss::Unreadable;
        let ci = self
            .classes
            .class_of(self.mem, obj, &self.off)
            .ok_or(Unreadable)?;
        let card_ptr =
            mono::read_instance_ptr_nz(self.mem, obj, &ci, "m_cardIdInternal").ok_or(Unreadable)?;
        let card_id = mono::read_mono_string(self.mem, card_ptr).ok_or(Unreadable)?;
        if !looks_like_card_id(&card_id) {
            return Err(Unreadable);
        }
        let tags = mono::read_instance_ptr_nz(self.mem, obj, &ci, "m_tags").ok_or(Unreadable)?;
        let tags_ci = self
            .classes
            .class_of(self.mem, tags, &self.off)
            .ok_or(Unreadable)?;
        let dict =
            mono::read_instance_ptr_nz(self.mem, tags, &tags_ci, "m_values").ok_or(Unreadable)?;
        let values = self.assemble_tags(dict)?;
        if values[0] <= 0
            || values[1] <= 0
            || values[2..5].iter().any(|n| *n < 0)
            || mono::read_instance_ptr_nz(self.mem, obj, &ci, "m_tags") != Some(tags)
            || mono::read_instance_ptr_nz(self.mem, obj, &ci, "m_cardIdInternal") != Some(card_ptr)
        {
            return Err(Unreadable);
        }
        Ok(AssembleEntity {
            entity_id: values[0],
            controller: values[1],
            card_id,
            halves: [values[2], values[3]],
            target_id: values[4],
        })
    }

    fn assemble_tags(&self, obj: u64) -> Result<[i32; TAGS.len()], EntityMiss> {
        use EntityMiss::Unreadable;
        let ci = self.map_class(obj).ok_or(Unreadable)?;
        let field = |name| mono::read_instance_i32(self.mem, obj, &ci, name).ok_or(Unreadable);
        let count = field("_count")?;
        let free = field("_freeCount")?;
        let version = field("_version")?;
        let array = mono::read_instance_ptr_nz(self.mem, obj, &ci, "_entries").ok_or(Unreadable)?;
        if !(1..=4096).contains(&count)
            || !(0..=count).contains(&free)
            || count > self.net_array_len(array).ok_or(Unreadable)?
        {
            return Err(Unreadable);
        }
        if self.probe_budget.get() < count {
            return Err(EntityMiss::Budget);
        }
        self.probe_budget.set(self.probe_budget.get() - count);
        // This is TagMap.m_values: Dictionary<int,int>. Its Entry is four i32s
        // (hashCode,next,key,value), not the pointer-valued NetCache layout.
        let entries = self
            .mem
            .read_bytes(
                array.checked_add(PTR_SIZE * 4).ok_or(Unreadable)?,
                count as usize * 16,
            )
            .ok_or(Unreadable)?;
        let mut values = [0; TAGS.len()];
        let mut seen = HashSet::new();
        for entry in entries.as_chunks::<16>().0 {
            let word = |at: usize| {
                i32::from_le_bytes([entry[at], entry[at + 1], entry[at + 2], entry[at + 3]])
            };
            if word(0) < 0 {
                continue;
            }
            let key = word(8);
            if key < 0 || !seen.insert(key) {
                return Err(Unreadable);
            }
            if let Some(index) = TAGS.iter().position(|tag| *tag == key) {
                values[index] = word(12);
            }
        }
        (seen.len() == (count - free) as usize
            && mono::read_instance_i32(self.mem, obj, &ci, "_count") == Some(count)
            && mono::read_instance_i32(self.mem, obj, &ci, "_freeCount") == Some(free)
            && mono::read_instance_i32(self.mem, obj, &ci, "_version") == Some(version)
            && mono::read_instance_ptr_nz(self.mem, obj, &ci, "_entries") == Some(array))
        .then_some(values)
        .ok_or(Unreadable)
    }

    /// Which half the pointer is on. Every broken step is named, so a renamed
    /// button field cannot pass for "nothing hovered".
    fn assemble_hover(
        &self,
        obj: u64,
        ci: &ClassInfo,
        choices: &[AssembleEntity],
    ) -> Result<Option<AssembleHover>, &'static str> {
        let array = mono::read_instance_ptr_nz(self.mem, obj, ci, "m_assembleCardProperties")
            .ok_or("assemble:hover:props")?;
        let count = self
            .net_array_len(array)
            .filter(|n| (1..=MAX_CHOICES).contains(n))
            .ok_or("assemble:hover:propsLen")?;
        let mut hovered = None;
        for index in 0..count {
            let prop = array
                .checked_add(PTR_SIZE * (4 + index as u64))
                .and_then(|at| self.mem.read_ptr_nz(at))
                .ok_or("assemble:hover:prop")?;
            let prop_ci = self
                .classes
                .class_of(self.mem, prop, &self.off)
                .ok_or("assemble:hover:propClass")?;
            for (half, name) in [
                (1, "m_choiceFirstHalfButton"),
                (2, "m_choiceSecondHalfButton"),
            ] {
                let button = mono::read_instance_ptr_nz(self.mem, prop, &prop_ci, name)
                    .ok_or("assemble:hover:button")?;
                let button_ci = self
                    .classes
                    .class_of(self.mem, button, &self.off)
                    .ok_or("assemble:hover:buttonClass")?;
                let state =
                    mono::read_instance_i32(self.mem, button, &button_ci, "m_interactionState")
                        .ok_or("assemble:hover:state")?;
                // PegUIElement.InteractionState: Over=2, Down=3.
                if state == 2 || state == 3 {
                    if hovered.is_some() {
                        return Err("assemble:hover:ambiguous");
                    }
                    // Each visible card owns TWO different choice entities.
                    // HDT GetAssembleChoice filters by the opposite sentinel
                    // before applying the visual card index; never index the
                    // unfiltered ChoiceState list with this button index.
                    let choice = choices
                        .iter()
                        .filter(|c| {
                            c.halves[usize::from(2 - half)] == 1
                                && c.halves[usize::from(half - 1)] != 1
                        })
                        .nth(index as usize)
                        .ok_or("assemble:hover:choice")?;
                    hovered = Some(AssembleHover {
                        entity_id: choice.entity_id,
                        half,
                    });
                } else if !(0..=5).contains(&state) {
                    return Err("assemble:hover:stateValue");
                }
            }
        }
        if hovered.is_some()
            && mono::read_instance_ptr_nz(self.mem, obj, ci, "m_assembleCardProperties")
                != Some(array)
        {
            return Err(MISS_HOVER_CHANGED);
        }
        Ok(hovered)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mono::fixture::{node, Changing, Heap, Unreadable, OFF};
    use crate::mono::Classes;
    use std::cell::Cell;

    /// A friendly, visible assembly UI. Entity 70 is the target; `choices`
    /// are `(entity, first half, second half)` in ChoiceState order and
    /// `buttons[i]` are the interaction states of visual card `i`.
    struct Ui {
        heap: Heap,
        classes: Classes,
        manager: u64,
        state: u64,
        /// Per entity (target first): the TagMap entry array and dictionary.
        tags: Vec<(u64, u64)>,
    }

    const TARGET: i32 = 70;

    fn ui(choices: &[(i32, i32, i32)], buttons: &[[u64; 2]]) -> Ui {
        ui_with_button_field(choices, buttons, "m_interactionState")
    }

    fn ui_with_button_field(
        choices: &[(i32, i32, i32)],
        buttons: &[[u64; 2]],
        button_field: &'static str,
    ) -> Ui {
        let mut h = Heap::new();
        let id = h.mono_string("TIME_037");
        let mut entities = Vec::new();
        let mut tags = Vec::new();
        for &(eid, first, second) in std::iter::once(&(TARGET, 0, 0)).chain(choices) {
            let target = if eid == TARGET { 0 } else { TARGET };
            let (dict, arr) = h.int_dictionary(&[
                (53, eid),
                (50, 1),
                (4572, first),
                (4573, second),
                (4694, target),
            ]);
            let map = node(&mut h, "TagMap m_values", &[dict]);
            entities.push(node(&mut h, "Entity m_cardIdInternal m_tags", &[id, map]));
            tags.push((arr, dict));
        }
        let cards: Vec<_> = entities[1..]
            .iter()
            .map(|e| node(&mut h, "Card m_entity", &[*e]))
            .collect();
        let items = h.list(&cards);
        let array = h.mem.read_ptr(items + 16).expect("card array");
        let list = node(
            &mut h,
            "List _items _size _version",
            &[array, cards.len() as u64, 0],
        );
        let state = node(
            &mut h,
            "ChoiceState m_isFriendly? m_hideChoiceUI? m_choiceID m_sourceEntityId m_cards",
            &[1, 0, 7, 70, list],
        );
        let row: &'static str = if button_field == "m_interactionState" {
            "UIBButton m_interactionState"
        } else {
            "UIBButton m_renamedState"
        };
        let props: Vec<_> = buttons
            .iter()
            .map(|[first, second]| {
                let first = node(&mut h, row, &[*first]);
                let second = node(&mut h, row, &[*second]);
                node(
                    &mut h,
                    "AssembleChoiceParams m_choiceFirstHalfButton m_choiceSecondHalfButton",
                    &[first, second],
                )
            })
            .collect();
        let props_list = h.list(&props);
        let props = h.mem.read_ptr(props_list + 16).expect("props array");
        let manager = node(
            &mut h,
            "AssembleUIManager m_instance* m_isShowingAssembleUI? m_choicesConcealed? \
             m_isPerformingOutroSequence? m_cachedChoiceState m_assembleTarget \
             m_currentAssembleChoice m_assembleCardProperties",
            &[0, 1, 0, 0, state, entities[0], 0, props],
        );
        let classes = h.classes(&[("AssembleUIManager", manager)]);
        Ui {
            heap: h,
            classes,
            manager,
            state,
            tags,
        }
    }

    impl Ui {
        fn read(&self) -> AssembleRead {
            Reader::new(&self.heap.mem, &self.classes, OFF).read_assemble_full()
        }

        fn read_with_budget(&self, budget: i32) -> AssembleRead {
            Reader::with_budget(
                &self.heap.mem,
                &self.classes,
                OFF,
                Rc::new(Cell::new(budget)),
            )
            .read_assemble_full()
        }

        fn hovered(&self) -> Option<(i32, u8)> {
            let read = self.read();
            assert_eq!(read.miss, None);
            read.state
                .expect("visible assembly UI")
                .hovered
                .map(|h| (h.entity_id, h.half))
        }
    }

    /// Two visual cards, four choice entities: A/C offer first halves, B/D
    /// second halves. The button index counts within the filtered halves.
    const TWO_CARDS: [(i32, i32, i32); 4] = [(91, 0, 1), (92, 1, 0), (93, 0, 1), (94, 1, 0)];

    #[test]
    fn hover_maps_the_visual_index_within_the_offered_halves() {
        let none = ui(&TWO_CARDS, &[[0, 0], [0, 0]]);
        let read = none.read();
        let state = read.state.expect("visible assembly UI");
        assert_eq!(read.miss, None);
        assert_eq!(
            state
                .choices
                .iter()
                .map(|c| (c.entity_id, c.halves))
                .collect::<Vec<_>>(),
            [(91, [0, 1]), (92, [1, 0]), (93, [0, 1]), (94, [1, 0])],
            "ChoiceState order is kept"
        );
        assert_eq!((state.target.entity_id, state.choice_id), (70, 7));
        assert_eq!(state.hovered, None);
        assert_eq!(ui(&TWO_CARDS, &[[0, 0], [2, 0]]).hovered(), Some((93, 1)));
        assert_eq!(
            ui(&TWO_CARDS, &[[0, 0], [0, 2]]).hovered(),
            Some((94, 2)),
            "second-half button of the second card"
        );
        assert_eq!(
            ui(&TWO_CARDS, &[[0, 3], [0, 0]]).hovered(),
            Some((92, 2)),
            "Down counts as hovered"
        );
    }

    #[test]
    fn a_broken_hover_chain_keeps_the_candidates() {
        for (ui, miss) in [
            (
                ui_with_button_field(&TWO_CARDS, &[[2, 0], [0, 0]], "m_renamedState"),
                "assemble:hover:state",
            ),
            (
                ui(&TWO_CARDS, &[[2, 0], [0, 2]]),
                "assemble:hover:ambiguous",
            ),
            (
                ui(&TWO_CARDS, &[[0, 9], [0, 0]]),
                "assemble:hover:stateValue",
            ),
            (ui(&[(91, 0, 1)], &[[0, 2]]), "assemble:hover:choice"),
        ] {
            let read = ui.read();
            assert_eq!(read.miss, Some(miss));
            let state = read.state.expect("candidates survive a hover miss");
            assert_eq!(state.hovered, None, "{miss}");
            let plain = Reader::new(&ui.heap.mem, &ui.classes, OFF).read_assemble();
            assert_eq!(plain, Ok(Some(state)), "{miss}");
        }
    }

    #[test]
    fn missing_class_and_renamed_instance_field_are_misses_not_closed_ui() {
        let ui = ui(&TWO_CARDS, &[[0, 0], [0, 0]]);
        let empty = Classes::empty();
        let read = Reader::new(&ui.heap.mem, &empty, OFF).read_assemble_full();
        assert_eq!(
            read,
            AssembleRead {
                state: None,
                miss: Some("assemble:class")
            }
        );

        let mut h = Heap::new();
        let renamed = node(
            &mut h,
            "AssembleUIManager s_instance* m_isShowingAssembleUI?",
            &[0, 1],
        );
        let classes = h.classes(&[("AssembleUIManager", renamed)]);
        let read = Reader::new(&h.mem, &classes, OFF).read_assemble_full();
        assert_eq!(read.miss, Some("assemble:instanceField"));
        assert_eq!(read.state, None);
    }

    #[test]
    fn closed_concealed_and_opponent_ui_read_as_nothing_shown() {
        let mut ui = ui(&TWO_CARDS, &[[0, 0], [0, 0]]);
        let class = ui.classes.get("AssembleUIManager").expect("class");
        let statics = mono::static_data(&ui.heap.mem, &class, &OFF).expect("statics");
        for (at, value) in [
            (ui.manager + 24, 0),
            (ui.manager + 32, 1),
            (ui.manager + 40, 1),
            (ui.state + 16, 0),
            (ui.state + 24, 1),
            (statics + 16, 0),
        ] {
            let old = ui.heap.mem.read_ptr(at).expect("fixture word");
            ui.heap.mem.put_u64(at, value);
            assert_eq!(ui.read(), AssembleRead::default(), "{at:#x}");
            ui.heap.mem.put_u64(at, old);
        }
        assert!(ui.read().state.is_some());
    }

    /// Only a readable null singleton means the UI is closed. An unreadable
    /// slot is a miss on the reader side (not hot), so the host keeps the
    /// log-side choice instead of hiding it; a class whose runtimeInfo reads 0
    /// is not initialised in this domain yet and still reads as closed.
    #[test]
    fn an_unreadable_singleton_slot_is_a_miss_not_a_closed_ui() {
        let mut ui = ui(&TWO_CARDS, &[[0, 0], [0, 0]]);
        let class = ui.classes.get("AssembleUIManager").expect("class");
        let statics = mono::static_data(&ui.heap.mem, &class, &OFF).expect("statics");
        let slot = statics + 16;
        let unreadable = Unreadable {
            mem: &ui.heap.mem,
            address: slot,
        };
        let read = Reader::new(&unreadable, &ui.classes, OFF).read_assemble_full();
        assert_eq!(
            read,
            AssembleRead {
                state: None,
                miss: Some("assemble:instance")
            }
        );
        assert!(!assemble_miss_while_shown(MISS_INSTANCE));

        ui.heap.mem.put_u64(slot, 0);
        assert_eq!(
            ui.read(),
            AssembleRead::default(),
            "a readable null is closed"
        );
        ui.heap.mem.put_u64(slot, ui.manager);
        assert!(ui.read().state.is_some(), "a readable pointer still reads");

        // runtimeInfo reads 0: not initialised in this domain yet, so closed.
        ui.heap
            .mem
            .put_u64(class.address + OFF.type_definition_runtime_info as u64, 0);
        let fresh = ui.heap.classes(&[("AssembleUIManager", ui.manager)]);
        let read = Reader::new(&ui.heap.mem, &fresh, OFF).read_assemble_full();
        assert_eq!(read, AssembleRead::default());
    }

    /// A class whose vtable is still unknown is only "not initialised" when
    /// its runtimeInfo slot reads 0. When that slot cannot be read at all,
    /// nothing is known about the singleton, so the result is the same miss
    /// as an unreadable slot, not a closed UI.
    #[test]
    fn an_unreadable_runtime_info_is_a_miss_not_a_closed_ui() {
        let ui = ui(&TWO_CARDS, &[[0, 0], [0, 0]]);
        let class = ui.classes.get("AssembleUIManager").expect("class");
        // Fresh table: built classes start without a vtable.
        let fresh = ui.heap.classes(&[("AssembleUIManager", ui.manager)]);
        let no_runtime_info = Unreadable {
            mem: &ui.heap.mem,
            address: class.address + OFF.type_definition_runtime_info as u64,
        };
        let read = Reader::new(&no_runtime_info, &fresh, OFF).read_assemble_full();
        assert_eq!(
            read,
            AssembleRead {
                state: None,
                miss: Some("assemble:instance")
            }
        );
        // The same table reads normally once the slot is readable again.
        let read = Reader::new(&ui.heap.mem, &fresh, OFF).read_assemble_full();
        assert_eq!(read.miss, None);
        assert!(read.state.is_some());
    }

    #[test]
    fn changes_during_the_walk_reject_the_whole_group() {
        let ui = ui(&TWO_CARDS, &[[0, 0], [0, 0]]);
        for (at, offset, miss) in [
            (ui.state + 32, 0, "assemble:changed"),
            (ui.tags[2].0 + 32, 12 + 16 * 2, "assemble:choicesChanged"),
            (ui.tags[1].1 + 32, 0, "assemble:choiceEntity"),
        ] {
            let changing = Changing::new(&ui.heap.mem, at, offset, &999_i32.to_le_bytes());
            let read = Reader::new(&changing, &ui.classes, OFF).read_assemble_full();
            assert_eq!(read.miss, Some(miss), "{at:#x}");
            assert_eq!(read.state, None, "{miss} keeps no candidates");
        }
    }

    #[test]
    fn an_exhausted_probe_budget_is_reported_as_budget() {
        // One choice: target 5 + choice 5, re-check choice 5 + target 5.
        let ui = ui(&[(91, 0, 1)], &[[0, 0]]);
        for budget in [0, 5, 9, 10, 15, 19] {
            let read = ui.read_with_budget(budget);
            assert_eq!(read.miss, Some("assemble:budget"), "budget {budget}");
            assert_eq!(read.state, None);
        }
        let read = ui.read_with_budget(20);
        assert_eq!(read.miss, None);
        assert!(read.state.is_some());
    }

    #[test]
    fn miss_kinds_separate_reader_gaps_from_shown_ui() {
        for miss in [
            MISS_CLASS,
            MISS_INSTANCE_FIELD,
            MISS_INSTANCE,
            MISS_VISIBILITY,
        ] {
            assert!(!assemble_miss_while_shown(miss), "{miss}");
        }
        for miss in [
            "assemble:cards",
            "assemble:identity",
            MISS_CHANGED,
            MISS_BUDGET,
            "assemble:hover:state",
        ] {
            assert!(assemble_miss_while_shown(miss), "{miss}");
        }
        for miss in [MISS_CHANGED, MISS_CHOICES_CHANGED, MISS_HOVER_CHANGED] {
            assert_eq!(assemble_miss_kind(miss), MISS_CHANGED);
        }
        for miss in [
            MISS_BUDGET,
            MISS_INSTANCE,
            "assemble:identity",
            "assemble:hover:state",
        ] {
            assert_eq!(assemble_miss_kind(miss), miss);
        }
    }

    #[test]
    fn hover_entity_reads_concealed_secret_orb_without_card_id() {
        let mut h = Heap::new();
        let empty = h.mono_string("");
        let (dict, _) = h.int_dictionary(&[(53, 88), (50, 2), (49, crate::protocol::ZONE_SECRET)]);
        let map = node(&mut h, "TagMap m_values", &[dict]);
        let ent = node(&mut h, "Entity m_cardIdInternal m_tags", &[empty, map]);
        let card = node(&mut h, "Card m_entity", &[ent]);
        let classes = h.classes(&[]);
        let reader = Reader::new(&h.mem, &classes, OFF);
        assert_eq!(
            reader.hover_entity(card),
            Some((
                None,
                crate::protocol::HoverEntity {
                    id: 88,
                    controller: 2,
                    zone: Some(crate::protocol::ZONE_SECRET),
                }
            ))
        );
    }
}
