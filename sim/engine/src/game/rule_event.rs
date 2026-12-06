use super::Game;
use crate::ir::{ExecutionId, Position};
use alloc::borrow::Cow;
use alloc::sync::Arc;
use core::cmp::Ordering;
use core::fmt;
#[cfg(feature = "runner")]
use core::mem::take;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Value, json};

#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum EventCause {
    #[default]
    None,
    Rule(Cow<'static, str>),
    Decision(Arc<str>),
    Event(Arc<str>),
    Execution(ExecutionId),
    Legacy(Arc<LegacyCause>),
}

#[derive(Debug)]
pub(super) struct LegacyCause {
    json: Value,
    key: String,
}

impl PartialEq for LegacyCause {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

impl Eq for LegacyCause {}

impl PartialOrd for LegacyCause {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for LegacyCause {
    fn cmp(&self, other: &Self) -> Ordering {
        self.key.cmp(&other.key)
    }
}

impl EventCause {
    pub(super) const fn rule(number: &'static str) -> Self {
        Self::Rule(Cow::Borrowed(number))
    }

    pub(super) fn rule_number(&self) -> Option<&str> {
        match self {
            Self::Rule(rule) => Some(rule),
            Self::Legacy(cause) => cause.json.get("rule").and_then(Value::as_str),
            Self::None | Self::Decision(_) | Self::Event(_) | Self::Execution(_) => None,
        }
    }

    pub(super) fn execution(&self) -> Option<ExecutionId> {
        match self {
            Self::Execution(id) => Some(*id),
            Self::Legacy(cause) => cause
                .json
                .pointer("/effect/execution")
                .and_then(Value::as_u64)
                .map(ExecutionId),
            Self::None | Self::Decision(_) | Self::Event(_) | Self::Rule(_) => None,
        }
    }

    pub(super) fn parent(&self) -> Option<&str> {
        match self {
            Self::Event(id) => Some(id),
            Self::Legacy(cause) => cause.json.get("event").and_then(Value::as_str),
            Self::None | Self::Decision(_) | Self::Execution(_) | Self::Rule(_) => None,
        }
    }

    pub(super) fn is_decision(&self) -> bool {
        match self {
            Self::Decision(_) => true,
            Self::Legacy(cause) => cause.json.get("decision").is_some_and(Value::is_string),
            Self::None | Self::Event(_) | Self::Execution(_) | Self::Rule(_) => false,
        }
    }

    pub(super) fn legacy_packet(&self) -> Value {
        match self {
            Self::None => Value::Null,
            Self::Rule(rule) => json!({"rule":rule}),
            Self::Decision(node) => json!({"decision":node}),
            Self::Event(id) => json!({"event":id}),
            Self::Execution(id) => json!({"effect":{"execution":id.0}}),
            Self::Legacy(cause) => cause.json.clone(),
        }
    }
}

impl Serialize for EventCause {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        self.legacy_packet().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for EventCause {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let json = Value::deserialize(deserializer)?;
        if json.is_null() {
            return Ok(Self::None);
        }
        if let Some(fields) = json.as_object()
            && fields.len() == 1
        {
            if let Some(rule) = fields.get("rule").and_then(Value::as_str) {
                return Ok(Self::Rule(Cow::Owned(rule.to_owned())));
            }
            if let Some(node) = fields.get("decision").and_then(Value::as_str) {
                return Ok(Self::Decision(Arc::from(node)));
            }
            if let Some(id) = fields.get("event").and_then(Value::as_str) {
                return Ok(Self::Event(Arc::from(id)));
            }
            if let Some(effect) = fields.get("effect").and_then(Value::as_object)
                && effect.len() == 1
                && let Some(id) = effect.get("execution").and_then(Value::as_u64)
            {
                return Ok(Self::Execution(ExecutionId(id)));
            }
        }
        // Older positions can supply an arbitrary cause, including extra annotations.
        Ok(Self::Legacy(Arc::new(LegacyCause {
            key: json.to_string(),
            json,
        })))
    }
}

#[derive(Clone, Copy)]
pub(super) enum ResourceChange<'event> {
    Pp,
    MaximumPp { source: &'event str },
    Ep { source: &'event str },
}

impl ResourceChange<'_> {
    pub(super) const fn name(self) -> &'static str {
        match self {
            Self::Pp => "pp",
            Self::MaximumPp { .. } => "maximum_pp",
            Self::Ep { .. } => "ep",
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct NumberChange<T = i64> {
    pub(super) before: T,
    pub(super) after: T,
    pub(super) amount: i64,
}

#[derive(Clone, Copy)]
pub(super) struct Location<'event> {
    pub(super) controller: &'event str,
    pub(super) zone: &'event str,
}

impl fmt::Display for Location<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.controller, self.zone)
    }
}

#[derive(Clone, Copy)]
pub(super) enum RuleEvent<'event> {
    Move {
        object: &'event str,
        from: Location<'event>,
        to: Location<'event>,
        position: Option<Position>,
        creation_card: Option<&'event str>,
        creation_source: Option<&'event str>,
    },
    Enter {
        object: &'event str,
        from: Location<'event>,
        to: Location<'event>,
        card: Option<&'event str>,
        face_up: Option<bool>,
    },
    Draw {
        player: &'event str,
        object: &'event str,
    },
    Discard {
        player: &'event str,
        object: &'event str,
    },
    Play {
        object: &'event str,
    },
    Resolve {
        object: &'event str,
    },
    Damage {
        source: &'event str,
        target: &'event str,
        change: NumberChange,
    },
    Posture {
        object: &'event str,
        acted: bool,
    },
    Reveal {
        object: &'event str,
        to: &'event str,
        source: &'event str,
    },
    Facing {
        object: &'event str,
        face_up: bool,
    },
    Attack {
        attacker: &'event str,
        target: &'event str,
    },
    Destroy {
        object: &'event str,
        source: Option<&'event str>,
    },
    Banish {
        object: &'event str,
        source: Option<&'event str>,
    },
    Replacement {
        object: &'event str,
        original: &'static str,
        replacement: &'static str,
    },
    Erase {
        object: &'event str,
    },
    Equip {
        object: &'event str,
        equipment: &'event str,
    },
    LimitBreak {
        object: &'event str,
        material: &'event str,
        final_break: bool,
    },
    Evolve {
        object: &'event str,
        with: &'event str,
    },
    SuperEvolve {
        object: &'event str,
    },
    Counter {
        object: &'event str,
        name: &'event str,
        change: NumberChange<i128>,
    },
    Resource {
        player: &'event str,
        kind: ResourceChange<'event>,
        change: NumberChange,
    },
    Dice {
        player: &'event str,
        result: u64,
    },
    SkipTurn {
        player: &'event str,
        extra: bool,
    },
    Control {
        object: &'event str,
        from: &'event str,
        to: &'event str,
    },
    Result {
        player: &'event str,
        won: bool,
        ability: Option<&'event Value>,
    },
}

impl<'event> RuleEvent<'event> {
    pub(super) const fn object(&self) -> Option<&'event str> {
        match self {
            Self::Move { object, .. }
            | Self::Enter { object, .. }
            | Self::Draw { object, .. }
            | Self::Discard { object, .. }
            | Self::Play { object }
            | Self::Resolve { object }
            | Self::Posture { object, .. }
            | Self::Reveal { object, .. }
            | Self::Facing { object, .. }
            | Self::Destroy { object, .. }
            | Self::Banish { object, .. }
            | Self::Replacement { object, .. }
            | Self::Erase { object }
            | Self::Equip { object, .. }
            | Self::LimitBreak { object, .. }
            | Self::Evolve { object, .. }
            | Self::SuperEvolve { object }
            | Self::Counter { object, .. }
            | Self::Control { object, .. } => Some(object),
            Self::Damage { .. }
            | Self::Attack { .. }
            | Self::Resource { .. }
            | Self::Dice { .. }
            | Self::SkipTurn { .. }
            | Self::Result { .. } => None,
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "The legacy event adapter describes the full union."
    )]
    fn legacy_packet(&self) -> Value {
        match *self {
            Self::Move {
                object,
                from,
                to,
                position,
                creation_card,
                creation_source,
            } => {
                let mut packet = json!({"kind":"移動","object":object,"from":from.to_string(),"to":to.to_string()});
                if let Some(card) = creation_card {
                    packet["card"] = json!(card);
                }
                if let Some(source) = creation_source {
                    packet["source"] = json!(source);
                }
                if let Some(position) = position {
                    packet["position"] = match position {
                        Position::Top {} => json!(1_u8),
                        Position::Bottom {} => json!("bottom"),
                        Position::Index { index } => json!(index.0.get()),
                    };
                }
                packet
            }
            Self::Enter {
                object,
                from,
                to,
                card,
                face_up,
            } => {
                let mut packet = json!({"kind":"場に出す","object":object,"from":from.to_string(),"to":to.to_string()});
                if let Some(card) = card {
                    packet["card"] = json!(card);
                }
                if let Some(face_up) = face_up {
                    packet["face_up"] = json!(face_up);
                }
                packet
            }
            Self::Draw { player, object } => json!({"kind":"引く","player":player,"object":object}),
            Self::Discard { player, object } => {
                json!({"kind":"捨てる","player":player,"object":object})
            }
            Self::Play { object } => json!({"kind":"プレイ","object":object}),
            Self::Resolve { object } => json!({"kind":"解決","object":object}),
            Self::Damage {
                source,
                target,
                change,
            } => {
                json!({"kind":"ダメージ","source":source,"target":target,"amount":change.amount,"before":change.before,"after":change.after})
            }
            Self::Posture { object, acted } => {
                json!({"kind":if acted {"アクト"} else {"スタンド"},"object":object})
            }
            Self::Reveal { object, to, source } => {
                json!({"kind":"公開","object":object,"to":to,"source":source})
            }
            Self::Facing { object, face_up } => {
                json!({"kind":"表向き／裏向き","object":object,"face_up":face_up})
            }
            Self::Attack { attacker, target } => {
                json!({"kind":"攻撃","attacker":attacker,"target":target})
            }
            Self::Destroy { object, source } | Self::Banish { object, source } => {
                let kind = if matches!(self, Self::Destroy { .. }) {
                    "破壊"
                } else {
                    "消滅"
                };
                let mut packet = json!({"kind":kind,"object":object});
                if let Some(source) = source {
                    packet["source"] = json!(source);
                }
                packet
            }
            Self::Replacement {
                object,
                original,
                replacement,
            } => {
                json!({"kind":"取代","object":object,"original":original,"replacement":replacement})
            }
            Self::Erase { object } => json!({"kind":"消去","object":object}),
            Self::Equip { object, equipment } => {
                json!({"kind":"装備","object":object,"equipment":equipment})
            }
            Self::LimitBreak {
                object,
                material,
                final_break,
            } => {
                json!({"kind":if final_break {"最終上限解放"} else {"上限解放"},"object":object,"material":material})
            }
            Self::Evolve { object, with } => json!({"kind":"進化","object":object,"with":with}),
            Self::SuperEvolve { object } => json!({"kind":"超進化","object":object}),
            Self::Counter {
                object,
                name,
                change,
            } => {
                json!({"kind":"カウンター","object":object,"name":name,"delta":change.amount,"before":change.before,"after":change.after})
            }
            Self::Resource {
                player,
                kind,
                change,
            } => match kind {
                ResourceChange::Pp => {
                    json!({"kind":"回復","player":player,"amount":change.amount,"before":change.before,"after":change.after})
                }
                ResourceChange::MaximumPp { source } => {
                    json!({"kind":"PP最大値変化","player":player,"source":source,"delta":change.amount,"before":change.before,"after":change.after})
                }
                ResourceChange::Ep { source } => {
                    json!({"kind":"EP変化","player":player,"source":source,"delta":change.amount,"before":change.before,"after":change.after})
                }
            },
            Self::Dice { player, result } => {
                json!({"kind":"サイコロ","player":player,"result":result})
            }
            Self::SkipTurn { player, extra } => {
                json!({"kind":"ターンスキップ","player":player,"extra":extra})
            }
            Self::Control { object, from, to } => {
                json!({"kind":"支配変更","object":object,"from":from,"to":to})
            }
            Self::Result {
                player,
                won,
                ability,
            } => {
                let mut packet = json!({"kind":if won {"勝利"} else {"敗北"},"player":player});
                if let Some(ability) = ability {
                    packet["ability"] = ability.clone();
                }
                packet
            }
        }
    }
}

impl Game {
    pub(super) fn emit_counter_change(
        &mut self,
        object: &str,
        key: &str,
        change: NumberChange<i128>,
        cause: &EventCause,
        group: u64,
    ) {
        let catalog = Arc::clone(&self.catalog);
        self.emit(
            &RuleEvent::Counter {
                object,
                name: catalog.counter_name(key),
                change,
            },
            cause,
            group,
        );
    }

    pub(super) fn emit(
        &mut self,
        event: &RuleEvent<'_>,
        cause: &EventCause,
        group: u64,
    ) -> Arc<str> {
        let node = self.replay.node.as_deref().unwrap_or(&self.node);
        let id = Arc::<str>::from(format!("{node}:e{}", self.state.next_event));
        self.state.next_event = self.state.next_event.saturating_add(1);
        if self.player_events.suppressed() {
            return id;
        }
        self.record_player_step(event, &id, cause, group);
        #[cfg(feature = "runner")]
        let trace = self.referee_events.is_some();
        #[cfg(not(feature = "runner"))]
        let trace = false;
        if !self.skip_step_events || trace {
            let mut packet = event.legacy_packet();
            if let Some(rule) = cause.rule_number() {
                packet["by"] = json!(format!("rule-{rule}"));
            }
            packet["id"] = json!(id);
            packet["cause"] = cause.legacy_packet();
            packet["group"] = json!(group);
            #[cfg(feature = "runner")]
            if trace {
                let traced = if self.skip_step_events {
                    take(&mut packet)
                } else {
                    packet.clone()
                };
                self.referee_trace_event(traced, cause);
            }
            if !self.skip_step_events {
                self.emitted.push(packet);
            }
        }
        id
    }
}
