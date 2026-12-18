//! What the player's active boosters add to a battle, and how much of each the battle uses up.
//!
//! Ported from WT-Offline `apps/server/src/battle/battle-boosters.ts` (AGPL-3.0-or-later).

use std::collections::HashMap;

use crate::battle::economy::ExpEvent;
use crate::battle::report::ReportedCombatEvent;
use crate::battle::round_js;
use crate::items::{BoosterDefinition, StreakMode};

#[derive(Debug, Clone, PartialEq)]
pub struct ActiveBooster {
    pub uid: String,
    pub id: String,
    pub booster: BoosterDefinition,
    /// Stop condition progress before the battle (`items/<uid>/progress`).
    pub progress: i64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoosterPercent {
    pub wp: f64,
    pub rp: f64,
}

impl BoosterPercent {
    pub const ZERO: Self = Self { wp: 0.0, rp: 0.0 };
}

pub const NO_BOOSTER: BoosterPercent = BoosterPercent::ZERO;

#[derive(Debug, Clone, PartialEq)]
pub struct BoosterUse {
    pub booster: ActiveBooster,
    /// Stop condition progress after the battle.
    pub progress: i64,
    /// The stop condition is reached: the booster is used up.
    pub finished: bool,
}

const STACK_FACTORS: [f64; 5] = [1.0, 0.6, 0.4, 0.2, 0.1];
const KILL_CODES: [i32; 3] = [ExpEvent::KILL, ExpEvent::KILL_GROUND, ExpEvent::KILL_HUMAN];

#[derive(Debug, Clone)]
struct Coverage {
    booster: ActiveBooster,
    event_code: Option<i32>,
    players_only: bool,
    end: f64,
    end_covered: bool,
    used: i64,
}

pub struct BattleBoosters {
    coverage: Vec<Coverage>,
}

fn event_code_of(mode: &StreakMode) -> Option<i32> {
    match mode.mode_type.as_str() {
        "kill" => Some(ExpEvent::KILL),
        "kill_ground" => Some(ExpEvent::KILL_GROUND),
        "assist" => Some(ExpEvent::ASSIST),
        _ => None,
    }
}

fn players_only(mode: &StreakMode) -> bool {
    mode.raw.blocks.iter().any(|child| {
        child.name == "condition"
            && crate::profile::string_field(child, "type") == Some("targetIsPlayer")
    })
}

impl BattleBoosters {
    pub fn new(
        boosters: &[ActiveBooster],
        session_start: f64,
        session_end: f64,
        events: &[ReportedCombatEvent],
    ) -> Self {
        let coverage = boosters
            .iter()
            .filter_map(|booster| coverage_of(booster, session_start, session_end, events))
            .collect();
        Self { coverage }
    }

    pub fn applied(&self) -> Vec<ActiveBooster> {
        self.coverage
            .iter()
            .map(|coverage| coverage.booster.clone())
            .collect()
    }

    pub fn uses(&self) -> Vec<BoosterUse> {
        self.coverage
            .iter()
            .map(|coverage| {
                let progress = coverage.booster.progress + coverage.used;
                BoosterUse {
                    booster: coverage.booster.clone(),
                    progress,
                    finished: progress >= coverage.booster.booster.stop.count,
                }
            })
            .collect()
    }

    pub fn for_event(&self, event: &ReportedCombatEvent) -> BoosterPercent {
        if event.fact.friendly {
            return NO_BOOSTER;
        }
        let active: Vec<&Coverage> = self
            .coverage
            .iter()
            .filter(|coverage| {
                covers(coverage, event.time)
                    && (coverage.event_code.is_none()
                        || (coverage.event_code == Some(event.fact.code)
                            && (!coverage.players_only || event.fact.victim_is_player)))
            })
            .collect();
        percent_of(&active)
    }

    pub fn over_spans(&self, spans: &[(f64, f64)]) -> BoosterPercent {
        let general: Vec<&Coverage> = self
            .coverage
            .iter()
            .filter(|coverage| coverage.event_code.is_none())
            .collect();
        let mut length = 0.0;
        let mut wp = 0.0;
        let mut rp = 0.0;
        for (start, end) in spans {
            let mut cuts: Vec<f64> = vec![*start];
            cuts.extend(
                general
                    .iter()
                    .map(|coverage| coverage.end)
                    .filter(|time| *time > *start && *time < *end),
            );
            cuts.push(*end);
            cuts.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            for window in cuts.windows(2) {
                let (from, to) = (window[0], window[1]);
                if to <= from {
                    continue;
                }
                let mid = (from + to) / 2.0;
                let active: Vec<&Coverage> = general
                    .iter()
                    .copied()
                    .filter(|coverage| covers(coverage, mid))
                    .collect();
                let percent = percent_of(&active);
                length += to - from;
                wp += percent.wp * (to - from);
                rp += percent.rp * (to - from);
            }
        }
        if length > 0.0 {
            BoosterPercent {
                wp: wp / length,
                rp: rp / length,
            }
        } else {
            NO_BOOSTER
        }
    }
}

fn coverage_of(
    booster: &ActiveBooster,
    session_start: f64,
    session_end: f64,
    events: &[ReportedCombatEvent],
) -> Option<Coverage> {
    let def: &BoosterDefinition = &booster.booster;
    let left = def.stop.count - booster.progress;
    if left <= 0 || (def.wp_percent <= 0 && def.rp_percent <= 0) {
        return None;
    }
    let event_code = match &def.event {
        Some(event) => {
            let code = event_code_of(event)?;
            Some(code)
        }
        None => None,
    };
    let players_only = def.event.as_ref().is_some_and(players_only);
    let base = |end: f64, end_covered: bool, used: i64| Coverage {
        booster: booster.clone(),
        event_code,
        players_only,
        end,
        end_covered,
        used,
    };
    if def.stop.stop_type == "killedPlayers" || def.stop.stop_type == "killedGround" {
        let mut kills: Vec<f64> = events
            .iter()
            .filter(|event| {
                !event.fact.friendly
                    && if def.stop.stop_type == "killedPlayers" {
                        KILL_CODES.contains(&event.fact.code) && event.fact.victim_is_player
                    } else {
                        event.fact.code == ExpEvent::KILL_GROUND
                    }
            })
            .map(|event| event.time)
            .collect();
        kills.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let end = if left as usize <= kills.len() && left >= 1 {
            kills[(left - 1) as usize]
        } else {
            f64::INFINITY
        };
        return Some(base(end, true, left.min(kills.len() as i64)));
    }
    let duration = (session_end - session_start).max(0.0);
    if def.stop.stop_type != "sessionsStarted" || def.minutes_per_battle <= 0 {
        return Some(base(f64::INFINITY, true, 1));
    }
    let span = def.minutes_per_battle as f64 * 60.0;
    let used = left.min(1 + (duration / span).floor() as i64);
    Some(base(session_start + left as f64 * span, false, used))
}

fn covers(coverage: &Coverage, time: f64) -> bool {
    time < coverage.end || (coverage.end_covered && time == coverage.end)
}

fn percent_of(active: &[&Coverage]) -> BoosterPercent {
    let mut groups: HashMap<String, (Vec<f64>, Vec<f64>)> = HashMap::new();
    for coverage in active {
        let key = format!(
            "{}/{}",
            coverage
                .event_code
                .map(|code| code.to_string())
                .unwrap_or_default(),
            coverage.booster.booster.personal
        );
        let group = groups.entry(key).or_default();
        if coverage.booster.booster.wp_percent > 0 {
            group.0.push(coverage.booster.booster.wp_percent as f64);
        }
        if coverage.booster.booster.rp_percent > 0 {
            group.1.push(coverage.booster.booster.rp_percent as f64);
        }
    }
    let mut wp = 0.0;
    let mut rp = 0.0;
    for (wp_percents, rp_percents) in groups.values() {
        wp += stacked(wp_percents);
        rp += stacked(rp_percents);
    }
    BoosterPercent { wp, rp }
}

/// `calc_public_boost` of scripts globals/ranks_common_shared.nut.
pub fn stacked(percents: &[f64]) -> f64 {
    let last = STACK_FACTORS[STACK_FACTORS.len() - 1];
    let mut sorted = percents.to_vec();
    sorted.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
    let mut total = 0.0;
    for (index, percent) in sorted.iter().enumerate() {
        if index < STACK_FACTORS.len() {
            total += STACK_FACTORS[index] * percent;
        } else {
            let value = last * percent;
            total += if value > 1.0 { value } else { 1.0 };
        }
    }
    round_js(total) as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boosters_stack_by_descending_factor_and_add_a_floor_point_after_five() {
        assert_eq!(stacked(&[100.0, 50.0]), 130.0);
        assert_eq!(stacked(&[10.0, 10.0, 10.0, 10.0, 10.0, 10.0]), 24.0);
        assert_eq!(stacked(&[100.0, 100.0, 100.0, 100.0, 100.0, 100.0]), 240.0);
    }
}
