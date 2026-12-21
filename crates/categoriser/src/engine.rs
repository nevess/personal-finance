use std::collections::HashMap;

use pf_domain::{Direction, MatchField, MatchOp};
use regex::Regex;
use uuid::Uuid;

use crate::normalise::{fold, normalise_description};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleSpec {
    pub id: Uuid,
    /// Lower runs first.
    pub priority: i32,
    pub field: MatchField,
    pub op: MatchOp,
    pub pattern: String,
    pub direction: Direction,
    /// Bounds on the absolute amount, in minor units, inclusive.
    pub amount_min: Option<i64>,
    pub amount_max: Option<i64>,
    pub account_id: Option<Uuid>,
    pub category_id: Uuid,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RuleError {
    #[error("the pattern is empty")]
    EmptyPattern,
    #[error("invalid regular expression: {0}")]
    Regex(String),
    #[error("amount_min is greater than amount_max")]
    AmountRange,
}

/// What the engine looks at. Text fields are already normalised.
#[derive(Debug, Clone, Copy)]
pub struct Facts<'a> {
    pub account_id: Uuid,
    pub amount_minor: i64,
    pub description_norm: &'a str,
    pub merchant: Option<&'a str>,
    pub operation_type: Option<&'a str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Rule { rule_id: Uuid, category_id: Uuid },
    Merchant { category_id: Uuid },
    Uncategorised,
}

enum Matcher {
    Contains(String),
    Word(Regex),
    Equals(String),
    StartsWith(String),
    Regex(Regex),
}

struct CompiledRule {
    spec: RuleSpec,
    matcher: Matcher,
}

impl CompiledRule {
    fn compile(spec: RuleSpec) -> Result<Self, RuleError> {
        if spec.pattern.trim().is_empty() {
            return Err(RuleError::EmptyPattern);
        }
        if let (Some(min), Some(max)) = (spec.amount_min, spec.amount_max)
            && min > max
        {
            return Err(RuleError::AmountRange);
        }
        let text = normalise_description(&spec.pattern);
        let matcher = match spec.op {
            MatchOp::Contains => Matcher::Contains(text),
            MatchOp::Equals => Matcher::Equals(text),
            MatchOp::StartsWith => Matcher::StartsWith(fold(&spec.pattern).trim_start().to_owned()),
            MatchOp::Word => {
                // Word boundaries that also work around symbols like "H&M".
                let re = format!(r"(?:^|[^\p{{L}}\p{{N}}]){}(?:$|[^\p{{L}}\p{{N}}])", regex::escape(&text));
                Matcher::Word(Regex::new(&re).map_err(|e| RuleError::Regex(e.to_string()))?)
            }
            MatchOp::Regex => Matcher::Regex(
                Regex::new(&format!("(?i){}", spec.pattern)).map_err(|e| RuleError::Regex(e.to_string()))?,
            ),
        };
        Ok(Self { spec, matcher })
    }

    fn matches(&self, facts: &Facts) -> bool {
        let spec = &self.spec;
        if spec.account_id.is_some_and(|a| a != facts.account_id) {
            return false;
        }
        let ok_direction = match spec.direction {
            Direction::Any => true,
            Direction::Debit => facts.amount_minor < 0,
            Direction::Credit => facts.amount_minor > 0,
        };
        let abs = facts.amount_minor.abs();
        if !ok_direction || spec.amount_min.is_some_and(|m| abs < m) || spec.amount_max.is_some_and(|m| abs > m) {
            return false;
        }

        let folded_type;
        let value = match spec.field {
            MatchField::Description => facts.description_norm,
            MatchField::Merchant => match facts.merchant {
                Some(m) => m,
                None => return false,
            },
            MatchField::OperationType => match facts.operation_type {
                Some(t) => {
                    folded_type = normalise_description(t);
                    &folded_type
                }
                None => return false,
            },
        };
        match &self.matcher {
            Matcher::Contains(p) => value.contains(p.as_str()),
            Matcher::Equals(p) => value == p,
            Matcher::StartsWith(p) => value.starts_with(p.as_str()),
            Matcher::Word(re) | Matcher::Regex(re) => re.is_match(value),
        }
    }
}

/// Checks a rule without building an engine (for validation before saving).
pub fn validate_rule(spec: &RuleSpec) -> Result<(), RuleError> {
    CompiledRule::compile(spec.clone()).map(|_| ())
}

pub struct Engine {
    rules: Vec<CompiledRule>,
    merchant_memory: HashMap<String, Uuid>,
}

impl Engine {
    /// Rules are applied by ascending priority; ties go to the oldest rule
    /// (UUID v7 ids sort by creation time).
    pub fn new(rules: Vec<RuleSpec>, merchant_memory: HashMap<String, Uuid>) -> Result<Self, (Uuid, RuleError)> {
        let mut compiled = rules
            .into_iter()
            .map(|r| CompiledRule::compile(r.clone()).map_err(|e| (r.id, e)))
            .collect::<Result<Vec<_>, _>>()?;
        compiled.sort_by_key(|r| (r.spec.priority, r.spec.id));
        Ok(Self { rules: compiled, merchant_memory })
    }

    pub fn decide(&self, facts: &Facts) -> Decision {
        if let Some(rule) = self.rules.iter().find(|r| r.matches(facts)) {
            return Decision::Rule { rule_id: rule.spec.id, category_id: rule.spec.category_id };
        }
        if let Some(category_id) = facts.merchant.and_then(|m| self.merchant_memory.get(m)) {
            return Decision::Merchant { category_id: *category_id };
        }
        Decision::Uncategorised
    }

    /// Whether one specific rule matches (for previews).
    pub fn rule_matches(spec: &RuleSpec, facts: &Facts) -> Result<bool, RuleError> {
        Ok(CompiledRule::compile(spec.clone())?.matches(facts))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(priority: i32, field: MatchField, op: MatchOp, pattern: &str, direction: Direction) -> RuleSpec {
        RuleSpec {
            id: Uuid::now_v7(),
            priority,
            field,
            op,
            pattern: pattern.into(),
            direction,
            amount_min: None,
            amount_max: None,
            account_id: None,
            category_id: Uuid::now_v7(),
        }
    }

    fn facts<'a>(desc: &'a str, merchant: Option<&'a str>, amount: i64) -> Facts<'a> {
        Facts { account_id: Uuid::nil(), amount_minor: amount, description_norm: desc, merchant, operation_type: None }
    }

    #[test]
    fn word_matching_respects_boundaries_and_symbols() {
        let meo = rule(1, MatchField::Description, MatchOp::Word, "meo", Direction::Any);
        assert!(Engine::rule_matches(&meo, &facts("COBRANCA SDD MEO SA", None, -1)).unwrap());
        assert!(!Engine::rule_matches(&meo, &facts("RESTAURANTE ROMEO", None, -1)).unwrap());
        let hm = rule(1, MatchField::Description, MatchOp::Word, "H&M", Direction::Any);
        assert!(Engine::rule_matches(&hm, &facts("COMPRA H&M COIMBRA", None, -1)).unwrap());
        let agua = rule(1, MatchField::Description, MatchOp::Word, "Águas do", Direction::Any);
        assert!(Engine::rule_matches(&agua, &facts("COBRANCA SDD AGUAS DO NORTE", None, -1)).unwrap());
    }

    #[test]
    fn direction_amount_and_account_filters() {
        let mut r = rule(1, MatchField::Description, MatchOp::Contains, "edp", Direction::Debit);
        assert!(Engine::rule_matches(&r, &facts("COBRANCA SDD EDP", None, -3_570)).unwrap());
        assert!(!Engine::rule_matches(&r, &facts("TRF CRED SEPA+ DE EXEMPLO SA-EDP", None, 100_548)).unwrap());
        r.amount_max = Some(1_000);
        assert!(!Engine::rule_matches(&r, &facts("COBRANCA SDD EDP", None, -3_570)).unwrap());
        r.amount_max = None;
        r.account_id = Some(Uuid::now_v7());
        assert!(!Engine::rule_matches(&r, &facts("COBRANCA SDD EDP", None, -3_570)).unwrap());
    }

    #[test]
    fn priority_then_merchant_memory() {
        let general = rule(1000, MatchField::Description, MatchOp::Word, "UBER", Direction::Debit);
        let specific = rule(900, MatchField::Description, MatchOp::Word, "UBER EATS", Direction::Debit);
        let remembered = Uuid::now_v7();
        let engine = Engine::new(
            vec![general.clone(), specific.clone()],
            HashMap::from([("PADARIA DO ZE".to_owned(), remembered)]),
        )
        .unwrap();

        assert_eq!(
            engine.decide(&facts("COMPRA UBER EATS LISBOA", None, -1_500)),
            Decision::Rule { rule_id: specific.id, category_id: specific.category_id }
        );
        assert_eq!(
            engine.decide(&facts("COMPRA UBER TRIP", None, -900)),
            Decision::Rule { rule_id: general.id, category_id: general.category_id }
        );
        assert_eq!(
            engine.decide(&facts("COMPRA MB PADARIA DO ZE", Some("PADARIA DO ZE"), -120)),
            Decision::Merchant { category_id: remembered }
        );
        assert_eq!(engine.decide(&facts("ALGO DESCONHECIDO", None, -1)), Decision::Uncategorised);
    }

    #[test]
    fn operation_type_merchant_and_regex_fields() {
        let lev = rule(1, MatchField::OperationType, MatchOp::Equals, "lev", Direction::Any);
        let f = Facts { operation_type: Some("LEV"), ..facts("X", None, -10_000) };
        assert!(Engine::rule_matches(&lev, &f).unwrap());
        assert!(!Engine::rule_matches(&lev, &facts("LEV", None, -1)).unwrap(), "no operation type");

        let merchant = rule(1, MatchField::Merchant, MatchOp::Equals, "Primark Coimbra", Direction::Any);
        assert!(Engine::rule_matches(&merchant, &facts("X", Some("PRIMARK COIMBRA"), -1)).unwrap());

        let re = rule(1, MatchField::Description, MatchOp::Regex, r"^trf .* para \d{9}$", Direction::Any);
        assert!(Engine::rule_matches(&re, &facts("TRF MBWAY PARA 912345678", None, -1)).unwrap());
    }

    #[test]
    fn rejects_invalid_rules() {
        let mut r = rule(1, MatchField::Description, MatchOp::Regex, "(", Direction::Any);
        assert!(matches!(validate_rule(&r), Err(RuleError::Regex(_))));
        r.op = MatchOp::Contains;
        r.pattern = "  ".into();
        assert_eq!(validate_rule(&r), Err(RuleError::EmptyPattern));
        r.pattern = "x".into();
        r.amount_min = Some(10);
        r.amount_max = Some(5);
        assert_eq!(validate_rule(&r), Err(RuleError::AmountRange));
    }
}
