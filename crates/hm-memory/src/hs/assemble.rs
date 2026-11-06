//! AssembleUIManager / ChoiceState / EntityBase, verified against the local
//! Assembly-CSharp metadata (SHA256 2408c5eae3d5ab083b8b290a7278147159e79a3c6e72e1d922ef44028ed16afb).
//! No Unity calls or code injection: all reads use the existing Mem interface.

use super::{looks_like_card_id, Reader};
use crate::mem::{Mem, PTR_SIZE};
use crate::mono::{self, ClassInfo};
use crate::protocol::{AssembleEntity, AssembleHover, AssembleState};
use std::collections::HashSet;
use std::rc::Rc;

const MAX_CHOICES: i32 = 32;
const TAGS: [i32; 5] = [53, 50, 4572, 4573, 4694];

impl<M: Mem> Reader<'_, M> {
    /// None means no visible friendly assembly UI. A structural failure is a
    /// diagnostic, never a partially populated candidate list.
    pub fn read_assemble(&self) -> Result<Option<AssembleState>, &'static str> {
        let ci = self
            .classes
            .get("AssembleUIManager")
            .ok_or("assemble:class")?;
        let Some(manager) = mono::read_static_ptr(self.mem, &ci, &self.off, "m_instance") else {
            return Ok(None);
        };
        if !self
            .assemble_visible(manager, &ci)
            .ok_or("assemble:visibility")?
        {
            return Ok(None);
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
            return Ok(None);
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
            .ok_or("assemble:targetEntity")?;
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
                .ok_or("assemble:choiceEntity")?;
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
                .ok_or("assemble:selectedEntity")?;
            choices
                .iter()
                .find(|c| **c == value)
                .map(|c| c.entity_id)
                .ok_or("assemble:selectedIdentity")
                .map(Some)?
        };
        let hovered = self.assemble_hover(manager, &ci, &choices);
        if entities
            .iter()
            .zip(&choices)
            .any(|(entity, value)| self.assemble_entity(*entity).as_ref() != Some(value))
            || (selected != 0
                && self.assemble_entity(selected).as_ref()
                    != choices
                        .iter()
                        .find(|c| Some(c.entity_id) == selected_entity_id))
        {
            return Err("assemble:choicesChanged");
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
            || self.assemble_entity(target).as_ref() != Some(&target_value)
        {
            return Err("assemble:changed");
        }
        Ok(Some(AssembleState {
            choice_id,
            source_entity_id,
            target: target_value,
            choices,
            selected_entity_id,
            hovered,
        }))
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

    fn assemble_entity(&self, obj: u64) -> Option<AssembleEntity> {
        let ci = self.classes.class_of(self.mem, obj, &self.off)?;
        let card_ptr = mono::read_instance_ptr_nz(self.mem, obj, &ci, "m_cardIdInternal")?;
        let card_id = mono::read_mono_string(self.mem, card_ptr)?;
        if !looks_like_card_id(&card_id) {
            return None;
        }
        let tags = mono::read_instance_ptr_nz(self.mem, obj, &ci, "m_tags")?;
        let tags_ci = self.classes.class_of(self.mem, tags, &self.off)?;
        let dict = mono::read_instance_ptr_nz(self.mem, tags, &tags_ci, "m_values")?;
        let values = self.assemble_tags(dict)?;
        if values[0] <= 0
            || values[1] <= 0
            || values[2..5].iter().any(|n| *n < 0)
            || mono::read_instance_ptr_nz(self.mem, obj, &ci, "m_tags") != Some(tags)
            || mono::read_instance_ptr_nz(self.mem, obj, &ci, "m_cardIdInternal") != Some(card_ptr)
        {
            return None;
        }
        Some(AssembleEntity {
            entity_id: values[0],
            controller: values[1],
            card_id,
            halves: [values[2], values[3]],
            target_id: values[4],
        })
    }

    fn assemble_tags(&self, obj: u64) -> Option<[i32; TAGS.len()]> {
        let ci = self.map_class(obj)?;
        let count = mono::read_instance_i32(self.mem, obj, &ci, "_count")?;
        let free = mono::read_instance_i32(self.mem, obj, &ci, "_freeCount")?;
        let version = mono::read_instance_i32(self.mem, obj, &ci, "_version")?;
        let array = mono::read_instance_ptr_nz(self.mem, obj, &ci, "_entries")?;
        if !(1..=4096).contains(&count)
            || !(0..=count).contains(&free)
            || count > self.net_array_len(array)?
            || self.probe_budget.get() < count
        {
            return None;
        }
        self.probe_budget.set(self.probe_budget.get() - count);
        // This is TagMap.m_values: Dictionary<int,int>. Its Entry is four i32s
        // (hashCode,next,key,value), not the pointer-valued NetCache layout.
        let entries = self
            .mem
            .read_bytes(array.checked_add(PTR_SIZE * 4)?, count as usize * 16)?;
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
                return None;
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
    }

    fn assemble_hover(
        &self,
        obj: u64,
        ci: &ClassInfo,
        choices: &[AssembleEntity],
    ) -> Option<AssembleHover> {
        let array = mono::read_instance_ptr_nz(self.mem, obj, ci, "m_assembleCardProperties")?;
        let count = self.net_array_len(array)?;
        if !(1..=MAX_CHOICES).contains(&count) {
            return None;
        }
        let mut hovered = None;
        for index in 0..count {
            let prop = self
                .mem
                .read_ptr_nz(array.checked_add(PTR_SIZE * (4 + index as u64))?)?;
            let prop_ci = self.classes.class_of(self.mem, prop, &self.off)?;
            for (half, name) in [
                (1, "m_choiceFirstHalfButton"),
                (2, "m_choiceSecondHalfButton"),
            ] {
                let button = mono::read_instance_ptr_nz(self.mem, prop, &prop_ci, name)?;
                let button_ci = self.classes.class_of(self.mem, button, &self.off)?;
                let state =
                    mono::read_instance_i32(self.mem, button, &button_ci, "m_interactionState")?;
                // PegUIElement.InteractionState: Over=2, Down=3.
                if state == 2 || state == 3 {
                    if hovered.is_some() {
                        return None;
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
                        .nth(index as usize)?;
                    hovered = Some(AssembleHover {
                        entity_id: choice.entity_id,
                        half,
                    });
                } else if !(0..=5).contains(&state) {
                    return None;
                }
            }
        }
        hovered.filter(|_| {
            mono::read_instance_ptr_nz(self.mem, obj, ci, "m_assembleCardProperties") == Some(array)
        })
    }
}
