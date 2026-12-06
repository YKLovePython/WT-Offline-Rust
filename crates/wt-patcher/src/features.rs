//! Game features (feature flags) the offline version turns on for every player.
//!
//! `char.vromfs.bin` `config/game_settings.blk` lists features as
//! `features{ <name>{ condition:t } }`; `condition:t=""` means every player has it (the UI
//! scripts ask with `hasFeature`, which falls back to the native `local_player_has_feature`).
//!
//! `AllowedToSkipBaseTutorials` / `AllowedToSkipBaseTankTutorials` let the player skip or close
//! every branch's base tutorial offer. `PaymentMethods` lets the online shop offer GJN payment
//! directly inside the Golden Eagles and Premium Account windows.

use wt_blk::{ensure_block, set_param, BlkBlock, BlkText, BlkValue};

pub const GAME_SETTINGS_PATH: &str = "config/game_settings.blk";

pub const OFFLINE_FEATURES: &[&str] = &[
    "AllowedToSkipBaseTutorials",
    "AllowedToSkipBaseTankTutorials",
    "PaymentMethods",
];

/// Give every player the features; returns the ones that were not on for everyone before.
pub fn enable_features_for_everyone(game_settings: &mut BlkBlock, names: &[&str]) -> Vec<String> {
    let features = ensure_block(game_settings, "features");
    let mut changed = Vec::new();
    for name in names {
        let feature = ensure_block(features, name);
        let already_on = feature
            .params
            .iter()
            .find(|param| param.name == "condition")
            .is_some_and(|param| matches!(&param.value, BlkValue::String(text) if text.is_empty()));
        if already_on {
            continue;
        }
        set_param(feature, "condition", BlkValue::String(BlkText::new()));
        changed.push((*name).to_string());
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use wt_blk::BlkParam;

    #[test]
    fn turns_features_on_and_reports_only_the_changes() {
        let mut settings = BlkBlock::new("");
        let mut features = BlkBlock::new("features");
        let mut restricted = BlkBlock::new("PaymentMethods");
        restricted
            .params
            .push(BlkParam::new("condition", BlkValue::String("ps4".into())));
        features.blocks.push(restricted);
        settings.blocks.push(features);

        let changed = enable_features_for_everyone(&mut settings, OFFLINE_FEATURES);
        assert_eq!(
            changed,
            vec![
                "AllowedToSkipBaseTutorials".to_string(),
                "AllowedToSkipBaseTankTutorials".to_string(),
                "PaymentMethods".to_string()
            ]
        );
        let features = &settings.blocks[0];
        assert_eq!(features.blocks.len(), 3);
        for feature in &features.blocks {
            assert_eq!(
                feature.params[0],
                BlkParam::new("condition", BlkValue::String(BlkText::new()))
            );
        }

        assert!(enable_features_for_everyone(&mut settings, OFFLINE_FEATURES).is_empty());
    }

    #[test]
    fn keeps_an_existing_condition_of_another_type() {
        let mut settings = BlkBlock::new("");
        let mut features = BlkBlock::new("features");
        let mut feature = BlkBlock::new("PaymentMethods");
        feature
            .params
            .push(BlkParam::new("condition", BlkValue::Int(1)));
        features.blocks.push(feature);
        settings.blocks.push(features);

        let changed = enable_features_for_everyone(&mut settings, &["PaymentMethods"]);
        assert_eq!(changed, vec!["PaymentMethods".to_string()]);
        assert_eq!(
            settings.blocks[0].blocks[0].params[0],
            BlkParam::new("condition", BlkValue::String(BlkText::new()))
        );
    }
}
