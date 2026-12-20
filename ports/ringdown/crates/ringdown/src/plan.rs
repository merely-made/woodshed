use serde_json::Value;

use alloc::string::String;

use crate::effects::{BankSpec, Effect, ParamError};
use crate::rpc::{Method, Request, RpcError, params};

#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub method: Method,
    pub params: Value,
}

impl Call {
    pub fn with_id(self, id: i64) -> Request {
        Request::new(id, self.method, self.params)
    }

    pub fn encode(&self, id: i64) -> Result<alloc::string::String, RpcError> {
        self.clone().with_id(id).encode()
    }
}

pub fn add_effect(slot: i64, effect: &Effect) -> Call {
    Call {
        method: Method::AddEffect,
        params: params::add_effect(slot, effect.to_value()),
    }
}

pub fn update_effect(slot: i64, index: i64, effect: &Effect) -> Call {
    Call {
        method: Method::UpdateEffect,
        params: params::update_effect(slot, index, effect.to_value()),
    }
}

pub fn remove_effect(slot: i64, index: i64) -> Call {
    Call {
        method: Method::RemoveEffect,
        params: params::remove_effect(slot, index),
    }
}

pub fn move_effect(slot: i64, from: i64, to: i64) -> Call {
    Call {
        method: Method::MoveEffect,
        params: params::move_effect(slot, from, to),
    }
}

pub fn switch_bank(slot: i64) -> Call {
    Call {
        method: Method::SwitchBank,
        params: params::bank(slot),
    }
}

pub fn set_bank_name(slot: i64, name: &str) -> Call {
    Call {
        method: Method::SetBankName,
        params: params::bank_name(slot, name),
    }
}

pub fn set_gain_bank(slot: i64, gain_db: f32) -> Call {
    Call {
        method: Method::SetGainBank,
        params: params::bank_gain(slot, gain_db),
    }
}

pub fn sustain_killer(slot: i64, killed: Option<bool>, reset: Option<bool>) -> Call {
    Call {
        method: Method::SustainKiller,
        params: params::sustain_killer(slot, killed, reset),
    }
}

pub fn move_bank(from: i64, to: i64) -> Call {
    Call {
        method: Method::MoveBank,
        params: params::move_bank(from, to),
    }
}

pub fn remove_bank(slot: i64) -> Call {
    Call {
        method: Method::RemoveBank,
        params: params::bank(slot),
    }
}

pub fn add_bank(slot: i64, bank: &BankSpec) -> Call {
    Call {
        method: Method::AddBank,
        params: params::add_bank(slot, bank.to_value()),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Edit {
    AddEffect {
        slot: i64,
        effect: Effect,
    },
    UpdateEffect {
        slot: i64,
        index: i64,
        effect: Effect,
    },
    RemoveEffect {
        slot: i64,
        index: i64,
    },
    MoveEffect {
        slot: i64,
        from: i64,
        to: i64,
    },
    SetBankName {
        slot: i64,
        name: String,
    },
    SetGainBank {
        slot: i64,
        gain_db: f32,
    },
    SustainKiller {
        slot: i64,
        killed: Option<bool>,
        reset: Option<bool>,
    },
    MoveBank {
        from: i64,
        to: i64,
    },
    RemoveBank {
        slot: i64,
    },
    AddBank {
        slot: i64,
        bank: BankSpec,
    },
}

impl Edit {
    pub fn call(&self) -> Call {
        match self {
            Edit::AddEffect { slot, effect } => add_effect(*slot, effect),
            Edit::UpdateEffect {
                slot,
                index,
                effect,
            } => update_effect(*slot, *index, effect),
            Edit::RemoveEffect { slot, index } => remove_effect(*slot, *index),
            Edit::MoveEffect { slot, from, to } => move_effect(*slot, *from, *to),
            Edit::SetBankName { slot, name } => set_bank_name(*slot, name),
            Edit::SetGainBank { slot, gain_db } => set_gain_bank(*slot, *gain_db),
            Edit::SustainKiller {
                slot,
                killed,
                reset,
            } => sustain_killer(*slot, *killed, *reset),
            Edit::MoveBank { from, to } => move_bank(*from, *to),
            Edit::RemoveBank { slot } => remove_bank(*slot),
            Edit::AddBank { slot, bank } => add_bank(*slot, bank),
        }
    }
}

pub fn start_metronome(
    bpm: Option<i64>,
    num: Option<i64>,
    den: Option<i64>,
    bars: Option<i64>,
) -> Result<Call, ParamError> {
    Ok(Call {
        method: Method::StartMetronome,
        params: params::metronome(bpm, num, den, bars)?,
    })
}

pub fn update_metronome(
    bpm: Option<i64>,
    num: Option<i64>,
    den: Option<i64>,
    bars: Option<i64>,
) -> Result<Call, ParamError> {
    Ok(Call {
        method: Method::UpdateMetronome,
        params: params::metronome(bpm, num, den, bars)?,
    })
}

pub fn stop_metronome() -> Call {
    Call {
        method: Method::StopMetronome,
        params: params::none(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::EffectKind;
    use alloc::string::String;
    use alloc::vec::Vec;

    fn wire(call: &Call) -> String {
        serde_json::to_string(&call.params).unwrap()
    }

    fn octave() -> Effect {
        Effect::new(EffectKind::Pitch).with("Shift", -12.0).unwrap()
    }

    #[test]
    fn add_effect_encodes_the_octave_oracle_exactly() {
        let call = add_effect(4, &octave());
        assert_eq!(call.method, Method::AddEffect);
        assert_eq!(
            call.encode(9).unwrap(),
            r#"{"jsonrpc":2.0,"id":9,"method":"AddEffect","params":{"bank_num":4,"effect":{"preset":"default","type":"Pitch","bypass":false,"params":[{"key":"Shift","value":-12.0}]}}}"#
        );
    }

    #[test]
    fn effect_chain_planners_pin_their_wire_bytes() {
        assert_eq!(
            wire(&update_effect(4, 1, &octave())),
            r#"{"bank_num":4,"effect_num":1,"effect":{"preset":"default","type":"Pitch","bypass":false,"params":[{"key":"Shift","value":-12.0}]}}"#
        );
        assert_eq!(
            wire(&remove_effect(4, 0)),
            r#"{"bank_num":4,"effect_num":0}"#
        );
        assert_eq!(
            wire(&move_effect(4, 0, 1)),
            r#"{"bank_num":4,"effect_num":0,"effect_dest":1}"#
        );
    }

    #[test]
    fn bank_planners_pin_their_wire_bytes() {
        assert_eq!(wire(&switch_bank(3)), r#"{"bank_num":3}"#);
        assert_eq!(
            wire(&set_bank_name(8, "ringdown")),
            r#"{"bank_num":8,"name":"ringdown"}"#
        );
        assert_eq!(
            wire(&set_gain_bank(0, -5.0)),
            r#"{"bank_num":0,"gain":-5.0}"#
        );
        assert_eq!(
            wire(&sustain_killer(8, Some(false), Some(false))),
            r#"{"bank_num":8,"killed":false,"reset":false}"#
        );
        assert_eq!(wire(&sustain_killer(8, None, None)), r#"{"bank_num":8}"#);
        assert_eq!(wire(&move_bank(0, 1)), r#"{"src":0,"dst":1}"#);
        assert_eq!(wire(&remove_bank(4)), r#"{"bank_num":4}"#);
        assert_eq!(
            wire(&add_bank(4, &BankSpec::new("octave").with_effect(octave()))),
            r#"{"bank_num":4,"bank":{"name":"octave","gain":20.0,"effects":[{"preset":"default","type":"Pitch","bypass":false,"params":[{"key":"Shift","value":-12.0}]}],"fbk_onoff":true,"fbk_params":[]}}"#
        );
    }

    #[test]
    fn metronome_planners_pin_their_wire_bytes_and_refuse_bad_den() {
        assert_eq!(
            wire(&start_metronome(Some(200), Some(7), Some(4), Some(4)).unwrap()),
            r#"{"bpm":200,"num":7,"den":4,"bars":4}"#
        );
        assert_eq!(
            wire(&update_metronome(Some(96), None, None, None).unwrap()),
            r#"{"bpm":96}"#
        );
        assert_eq!(wire(&stop_metronome()), r#"{}"#);
        assert_eq!(
            wire(&start_metronome(None, None, None, None).unwrap()),
            r#"{}"#
        );
        assert_eq!(
            wire(&update_metronome(None, Some(6), None, None).unwrap()),
            r#"{"num":6}"#
        );
        assert_eq!(
            update_metronome(None, None, Some(8), None).unwrap_err(),
            ParamError::DenNotAccepted(8)
        );
    }

    #[test]
    fn every_edit_plans_the_same_call_as_its_planner() {
        let bank = BankSpec::new("b");
        let pairs: Vec<(Edit, Call)> = alloc::vec![
            (
                Edit::AddEffect {
                    slot: 4,
                    effect: octave()
                },
                add_effect(4, &octave())
            ),
            (
                Edit::UpdateEffect {
                    slot: 4,
                    index: 1,
                    effect: octave()
                },
                update_effect(4, 1, &octave())
            ),
            (
                Edit::RemoveEffect { slot: 4, index: 0 },
                remove_effect(4, 0)
            ),
            (
                Edit::MoveEffect {
                    slot: 4,
                    from: 0,
                    to: 1
                },
                move_effect(4, 0, 1)
            ),
            (
                Edit::SetBankName {
                    slot: 8,
                    name: "ringdown".into()
                },
                set_bank_name(8, "ringdown")
            ),
            (
                Edit::SetGainBank {
                    slot: 0,
                    gain_db: -5.0
                },
                set_gain_bank(0, -5.0)
            ),
            (
                Edit::SustainKiller {
                    slot: 8,
                    killed: Some(false),
                    reset: None
                },
                sustain_killer(8, Some(false), None)
            ),
            (Edit::MoveBank { from: 0, to: 1 }, move_bank(0, 1)),
            (Edit::RemoveBank { slot: 4 }, remove_bank(4)),
            (
                Edit::AddBank {
                    slot: 4,
                    bank: bank.clone()
                },
                add_bank(4, &bank)
            ),
        ];
        for (edit, call) in &pairs {
            assert_eq!(&edit.call(), call, "{edit:?}");
        }
    }

    #[test]
    fn every_planner_matches_its_declared_shape() {
        let bank = BankSpec::new("b");
        let calls: Vec<Call> = alloc::vec![
            add_effect(0, &octave()),
            update_effect(0, 0, &octave()),
            remove_effect(0, 0),
            move_effect(0, 0, 1),
            switch_bank(0),
            set_bank_name(0, "n"),
            set_gain_bank(0, 0.0),
            sustain_killer(0, Some(true), None),
            move_bank(0, 1),
            remove_bank(0),
            add_bank(0, &bank),
            start_metronome(None, None, None, None).unwrap(),
            update_metronome(Some(120), None, None, None).unwrap(),
            stop_metronome(),
        ];
        for call in &calls {
            crate::rpc::assert_matches_shape(call.method, &call.params);
        }
    }
}
