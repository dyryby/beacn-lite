//! Pure dial-to-slot logic. No USB and no audio backends live here, so the
//! rules can be tested without hardware or Windows.

use crate::config::SlotTarget;
use crate::protocol::{ButtonId, ButtonState, DialId, InputEvent};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MixerSlot {
    pub volume: u8,
    pub muted: bool,
    pub target: SlotTarget,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MixerState {
    pub slots: Vec<MixerSlot>,
    pub page: usize,
    pub dials_per_page: usize,
    pub step_percent: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MapEffect {
    /// Volume and/or mute of a slot changed and should be pushed to audio.
    SlotChanged {
        slot: usize,
    },
    PageChanged {
        page: usize,
    },
}

impl MixerState {
    pub fn page_count(&self) -> usize {
        if self.slots.is_empty() {
            1
        } else {
            self.slots.len().div_ceil(self.dials_per_page.max(1))
        }
    }

    pub fn slot_for_dial(&self, dial: DialId) -> Option<usize> {
        let index = self.page * self.dials_per_page.max(1) + dial.index();
        if index < self.slots.len() {
            Some(index)
        } else {
            None
        }
    }

    pub fn clamp_page(&mut self) {
        let last = self.page_count().saturating_sub(1);
        if self.page > last {
            self.page = last;
        }
    }
}

/// Apply one hardware event. Dial motion changes volume by `delta * step`.
/// A positive turn while muted unmutes. Dial presses toggle mute; releases
/// are ignored so a hold does not double-toggle. Page buttons wrap inside
/// the configured slots.
pub fn apply_event(state: &mut MixerState, event: InputEvent) -> Vec<MapEffect> {
    match event {
        InputEvent::Dial { dial, delta } => {
            let Some(index) = state.slot_for_dial(dial) else {
                return Vec::new();
            };
            if delta == 0 {
                return Vec::new();
            }
            let step = i32::from(state.step_percent.max(1));
            let slot = &mut state.slots[index];
            let next = i32::from(slot.volume) + i32::from(delta) * step;
            let volume = next.clamp(0, 100) as u8;
            let mut changed = volume != slot.volume;
            slot.volume = volume;
            if slot.muted && delta > 0 {
                slot.muted = false;
                changed = true;
            }
            if changed {
                vec![MapEffect::SlotChanged { slot: index }]
            } else {
                Vec::new()
            }
        }
        InputEvent::Button {
            button,
            state: ButtonState::Released,
        } => {
            let _ = button;
            Vec::new()
        }
        InputEvent::Button {
            button,
            state: ButtonState::Pressed,
        } => match button {
            ButtonId::Dial1 | ButtonId::Dial2 | ButtonId::Dial3 | ButtonId::Dial4 => {
                let Some(dial) = button.dial() else {
                    return Vec::new();
                };
                let Some(index) = state.slot_for_dial(dial) else {
                    return Vec::new();
                };
                state.slots[index].muted = !state.slots[index].muted;
                vec![MapEffect::SlotChanged { slot: index }]
            }
            ButtonId::PageLeft => change_page(state, -1),
            ButtonId::PageRight => change_page(state, 1),
            ButtonId::AudienceMix
            | ButtonId::Audience1
            | ButtonId::Audience2
            | ButtonId::Audience3
            | ButtonId::Audience4 => Vec::new(),
        },
    }
}

fn change_page(state: &mut MixerState, delta: isize) -> Vec<MapEffect> {
    let count = state.page_count() as isize;
    if count <= 1 {
        return Vec::new();
    }
    let mut page = state.page as isize + delta;
    if page < 0 {
        page = count - 1;
    } else if page >= count {
        page = 0;
    }
    if page as usize == state.page {
        return Vec::new();
    }
    state.page = page as usize;
    vec![MapEffect::PageChanged { page: state.page }]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state_with(volumes: &[u8]) -> MixerState {
        MixerState {
            slots: volumes
                .iter()
                .map(|volume| MixerSlot {
                    volume: *volume,
                    muted: false,
                    target: SlotTarget::Master,
                })
                .collect(),
            page: 0,
            dials_per_page: 4,
            step_percent: 2,
        }
    }

    #[test]
    fn dial_applies_step_and_clamps() {
        let mut state = state_with(&[80, 10, 99, 0]);
        let effects = apply_event(
            &mut state,
            InputEvent::Dial {
                dial: DialId::Dial1,
                delta: 3,
            },
        );
        assert_eq!(effects, vec![MapEffect::SlotChanged { slot: 0 }]);
        assert_eq!(state.slots[0].volume, 86);

        apply_event(
            &mut state,
            InputEvent::Dial {
                dial: DialId::Dial3,
                delta: 20,
            },
        );
        assert_eq!(state.slots[2].volume, 100);

        apply_event(
            &mut state,
            InputEvent::Dial {
                dial: DialId::Dial2,
                delta: -30,
            },
        );
        assert_eq!(state.slots[1].volume, 0);
        let none = apply_event(
            &mut state,
            InputEvent::Dial {
                dial: DialId::Dial2,
                delta: -1,
            },
        );
        assert!(none.is_empty());
    }

    #[test]
    fn positive_turn_unmutes_but_negative_keeps_mute() {
        let mut state = state_with(&[40]);
        state.slots[0].muted = true;
        apply_event(
            &mut state,
            InputEvent::Dial {
                dial: DialId::Dial1,
                delta: -1,
            },
        );
        assert!(state.slots[0].muted);
        assert_eq!(state.slots[0].volume, 38);

        apply_event(
            &mut state,
            InputEvent::Dial {
                dial: DialId::Dial1,
                delta: 1,
            },
        );
        assert!(!state.slots[0].muted);
        assert_eq!(state.slots[0].volume, 40);
    }

    #[test]
    fn press_toggles_mute_release_does_not() {
        let mut state = state_with(&[50, 50, 50, 50]);
        apply_event(
            &mut state,
            InputEvent::Button {
                button: ButtonId::Dial2,
                state: ButtonState::Pressed,
            },
        );
        assert!(state.slots[1].muted);
        apply_event(
            &mut state,
            InputEvent::Button {
                button: ButtonId::Dial2,
                state: ButtonState::Released,
            },
        );
        assert!(state.slots[1].muted);
        apply_event(
            &mut state,
            InputEvent::Button {
                button: ButtonId::Dial2,
                state: ButtonState::Pressed,
            },
        );
        assert!(!state.slots[1].muted);
    }

    #[test]
    fn pages_shift_which_slot_a_dial_controls() {
        let mut state = state_with(&[1, 2, 3, 4, 5, 6]);
        let ignored = apply_event(
            &mut state,
            InputEvent::Button {
                button: ButtonId::Audience1,
                state: ButtonState::Pressed,
            },
        );
        assert!(ignored.is_empty());

        let effects = apply_event(
            &mut state,
            InputEvent::Button {
                button: ButtonId::PageRight,
                state: ButtonState::Pressed,
            },
        );
        assert_eq!(effects, vec![MapEffect::PageChanged { page: 1 }]);
        apply_event(
            &mut state,
            InputEvent::Dial {
                dial: DialId::Dial1,
                delta: 5,
            },
        );
        assert_eq!(state.slots[4].volume, 15);
        assert_eq!(state.slots[0].volume, 1);

        // Dial 3 on page 2 has no slot.
        let missing = apply_event(
            &mut state,
            InputEvent::Dial {
                dial: DialId::Dial3,
                delta: 1,
            },
        );
        assert!(missing.is_empty());

        apply_event(
            &mut state,
            InputEvent::Button {
                button: ButtonId::PageRight,
                state: ButtonState::Pressed,
            },
        );
        assert_eq!(state.page, 0, "page buttons wrap");
        apply_event(
            &mut state,
            InputEvent::Button {
                button: ButtonId::PageLeft,
                state: ButtonState::Pressed,
            },
        );
        assert_eq!(state.page, 1);
    }

    #[test]
    fn single_page_ignores_page_buttons() {
        let mut state = state_with(&[10, 20]);
        let effects = apply_event(
            &mut state,
            InputEvent::Button {
                button: ButtonId::PageLeft,
                state: ButtonState::Pressed,
            },
        );
        assert!(effects.is_empty());
        assert_eq!(state.page, 0);
    }
}
