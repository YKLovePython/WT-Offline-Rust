//! Offline battle reward defaults from `tuning/battle-economy.jsonc`.

use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VictimGroup {
    Ground,
    Air,
    Naval,
    Human,
}

impl VictimGroup {
    pub const ALL: [Self; 4] = [Self::Ground, Self::Air, Self::Naval, Self::Human];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ground => "ground",
            Self::Air => "air",
            Self::Naval => "naval",
            Self::Human => "human",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScoredEvent {
    Kill,
    Assist,
    SevereDamage,
    CriticalHit,
    Hit,
}

impl ScoredEvent {
    pub const ALL: [Self; 5] = [
        Self::Kill,
        Self::Assist,
        Self::SevereDamage,
        Self::CriticalHit,
        Self::Hit,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Kill => "kill",
            Self::Assist => "assist",
            Self::SevereDamage => "severeDamage",
            Self::CriticalHit => "criticalHit",
            Self::Hit => "hit",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BattleEconomyTuning {
    /// Destroyed-unit expClass -> victim group; classes not listed are "ground".
    pub victim_groups: HashMap<String, VictimGroup>,
    pub event_scores: HashMap<VictimGroup, HashMap<ScoredEvent, f64>>,
    pub capture_zone_score: HashMap<VictimGroup, f64>,
    pub naval_damage_score_per_point: f64,
    pub reference_score: HashMap<VictimGroup, f64>,
    pub friendly_kill_penalty_mul: f64,
}

impl Default for BattleEconomyTuning {
    fn default() -> Self {
        let mut victim_groups = HashMap::new();
        for class in [
            "exp_bomber",
            "exp_fighter",
            "exp_assault",
            "exp_helicopter",
            "exp_ufo",
        ] {
            victim_groups.insert(class.to_string(), VictimGroup::Air);
        }
        for class in [
            "exp_torpedo_boat",
            "exp_gun_boat",
            "exp_torpedo_gun_boat",
            "exp_submarine_chaser",
            "exp_destroyer",
            "exp_cruiser",
            "exp_naval_ferry_barge",
            "exp_ship",
            "exp_ca_ship",
            "exp_bb_ship",
            "exp_cv_ship",
        ] {
            victim_groups.insert(class.to_string(), VictimGroup::Naval);
        }
        for class in ["exp_human", "exp_infantry"] {
            victim_groups.insert(class.to_string(), VictimGroup::Human);
        }

        let mut event_scores = HashMap::new();
        let mut add_scores =
            |group: VictimGroup, kill: f64, assist: f64, severe: f64, critical: f64, hit: f64| {
                let mut table = HashMap::new();
                table.insert(ScoredEvent::Kill, kill);
                table.insert(ScoredEvent::Assist, assist);
                table.insert(ScoredEvent::SevereDamage, severe);
                table.insert(ScoredEvent::CriticalHit, critical);
                table.insert(ScoredEvent::Hit, hit);
                event_scores.insert(group, table);
            };
        add_scores(VictimGroup::Ground, 180.0, 120.0, 0.0, 30.0, 10.0);
        add_scores(VictimGroup::Air, 450.0, 300.0, 360.0, 150.0, 10.0);
        add_scores(VictimGroup::Naval, 30.0, 10.0, 15.0, 0.0, 0.0);
        add_scores(VictimGroup::Human, 180.0, 120.0, 0.0, 30.0, 10.0);

        let mut capture_zone_score = HashMap::new();
        capture_zone_score.insert(VictimGroup::Ground, 300.0);
        capture_zone_score.insert(VictimGroup::Air, 300.0);
        capture_zone_score.insert(VictimGroup::Naval, 200.0);
        capture_zone_score.insert(VictimGroup::Human, 300.0);

        let mut reference_score = HashMap::new();
        reference_score.insert(VictimGroup::Ground, 180.0);
        reference_score.insert(VictimGroup::Air, 450.0);
        reference_score.insert(VictimGroup::Naval, 216.0);
        reference_score.insert(VictimGroup::Human, 180.0);

        Self {
            victim_groups,
            event_scores,
            capture_zone_score,
            naval_damage_score_per_point: 0.18,
            reference_score,
            friendly_kill_penalty_mul: 1.0,
        }
    }
}
