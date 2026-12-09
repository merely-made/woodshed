//! Conversions at the private edge: the session's neutral tone mirrors to
//! the protocol's banks and effects, the effect catalog from
//! `ringdown::effects`, and the guitar's status.
use ringdown::effects::{BankSpec, DEFAULT_BANK_GAIN, Effect, EffectKind};
use ringdown::rpc::Status;
use ringdown_model::{
    EffectCatalog, EffectKindInfo, EffectParamInfo, ToneEffect, ToneParam, ToneSpec,
};
use ringdown_session::GuitarStatus;

/// The thirteen kinds the firmware implements and their knobs. The protocol
/// crate establishes keys only; ranges, defaults and units stay `None`.
pub fn catalog() -> EffectCatalog {
    EffectCatalog {
        kinds: EffectKind::ALL
            .iter()
            .map(|kind| EffectKindInfo {
                name: kind.wire_name().into(),
                params: kind
                    .keys()
                    .iter()
                    .map(|key| EffectParamInfo {
                        key: (*key).into(),
                        min: None,
                        max: None,
                        default: None,
                        unit: None,
                    })
                    .collect(),
            })
            .collect(),
        default_gain_db: Some(DEFAULT_BANK_GAIN),
    }
}

/// A checked effect: an unknown kind or knob is refused here, before the
/// wire, rather than answered `true` and dropped by the firmware.
///
/// # Errors
/// Names the unknown kind or key.
pub fn effect(tone: &ToneEffect) -> Result<Effect, String> {
    let kind = EffectKind::from_wire_name(&tone.kind)
        .ok_or_else(|| format!("Unknown effect `{}`", tone.kind))?;
    let mut effect = Effect::new(kind);
    effect.preset.clone_from(&tone.preset);
    effect.bypass = tone.bypass;
    for param in &tone.params {
        effect = effect
            .with(&param.key, param.value)
            .map_err(|error| error.to_string())?;
    }
    Ok(effect)
}

/// # Errors
/// Names the first effect the protocol refuses.
pub fn bank(tone: &ToneSpec) -> Result<BankSpec, String> {
    let mut bank = BankSpec::new(&tone.name)
        .gain_db(tone.gain_db)
        .feedback_suppression(tone.feedback_suppression);
    for fx in &tone.chain {
        bank = bank.with_effect(effect(fx)?);
    }
    bank.sustain_killed = tone.sustain_killed;
    Ok(bank)
}

/// The neutral mirror of a bank.
pub fn tone(bank: &BankSpec) -> ToneSpec {
    ToneSpec {
        name: bank.name.clone(),
        gain_db: bank.gain_db,
        feedback_suppression: bank.fbk_onoff,
        chain: bank
            .chain
            .iter()
            .map(|effect| ToneEffect {
                kind: effect.kind.clone(),
                preset: effect.preset.clone(),
                bypass: effect.bypass,
                params: effect
                    .params
                    .iter()
                    .map(|param| ToneParam {
                        key: param.key.clone(),
                        value: param.value,
                    })
                    .collect(),
            })
            .collect(),
        sustain_killed: bank.sustain_killed,
    }
}

pub fn status(status: &Status) -> GuitarStatus {
    GuitarStatus {
        identity: format!("{} {}", status.device, status.cpu_id)
            .trim()
            .to_string(),
        firmware: format!(
            "DSP {} / wireless {}",
            status.version_stm, status.version_esp
        ),
        battery: Some(status.battery_percent.round().clamp(0.0, 100.0) as u8),
        storage_gb: Some(status.free_space_gb),
    }
}
