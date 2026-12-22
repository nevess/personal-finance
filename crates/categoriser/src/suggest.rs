//! Suggests a category for a transaction nothing else could place, from the
//! categorised transaction whose description it most resembles (TF-IDF
//! weighted word overlap). A suggestion is only ever offered: the person
//! confirms it in the review queue.

use std::collections::{BTreeSet, HashMap};

use uuid::Uuid;

use crate::normalise::fold;

/// How alike two descriptions must be (0 to 1) for a suggestion.
const MIN_SCORE: f64 = 0.5;
/// A second category this close to the best makes it a toss-up: no suggestion.
const AMBIGUOUS: f64 = 0.85;

/// Words the bank writes around the part that matters.
const BOILERPLATE: &[&str] = &[
    "ADC",
    "APP",
    "CARTAO",
    "COBRANCA",
    "COMPRA",
    "CONTACTLESS",
    "CRED",
    "IMEDIATA",
    "MBWAY",
    "PAGAMENTO",
    "PARA",
    "SDD",
    "SEPA",
    "TERCEIROS",
    "TRF",
    "WAY",
];

/// A categorised transaction to learn from.
#[derive(Debug, Clone)]
pub struct Example<'a> {
    /// Its description (raw or normalised).
    pub text: &'a str,
    /// Money out; a suggestion never crosses from spending to income.
    pub debit: bool,
    pub category_id: Uuid,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Suggestion {
    pub category_id: Uuid,
    /// Index of the example it resembles most.
    pub example: usize,
    /// 0 to 1.
    pub score: f64,
}

/// The words of a description that say what it is: no numbers (card masks,
/// postal codes, references), nothing shorter than 3 letters, no boilerplate.
fn words(text: &str) -> BTreeSet<String> {
    fold(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3 && !w.chars().any(|c| c.is_numeric()) && !BOILERPLATE.contains(w))
        .map(str::to_owned)
        .collect()
}

pub struct Suggester {
    examples: Vec<(BTreeSet<String>, bool, Uuid)>,
    /// Which examples have each word.
    by_word: HashMap<String, Vec<usize>>,
}

impl Suggester {
    pub fn new(examples: &[Example<'_>]) -> Self {
        let examples: Vec<(BTreeSet<String>, bool, Uuid)> =
            examples.iter().map(|e| (words(e.text), e.debit, e.category_id)).collect();
        let mut by_word: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, (words, _, _)) in examples.iter().enumerate() {
            for word in words {
                by_word.entry(word.clone()).or_default().push(i);
            }
        }
        Self { examples, by_word }
    }

    /// A rare word counts for more than one half the examples have.
    fn weight(&self, word: &str) -> f64 {
        let seen = self.by_word.get(word).map_or(0, Vec::len) as f64;
        (1.0 + self.examples.len() as f64 / (1.0 + seen)).ln()
    }

    pub fn suggest(&self, text: &str, debit: bool) -> Option<Suggestion> {
        let words = words(text);
        let total: f64 = words.iter().map(|w| self.weight(w)).sum();
        // Only examples that share a word can score.
        let candidates: BTreeSet<usize> = words.iter().filter_map(|w| self.by_word.get(w)).flatten().copied().collect();
        // The best example of each category.
        let mut best: HashMap<Uuid, (f64, usize)> = HashMap::new();
        for i in candidates {
            let (theirs, their_debit, category_id) = &self.examples[i];
            if *their_debit != debit {
                continue;
            }
            // Twice what they share over what each has (Dice): two branches of
            // one chain differ in the town on both sides and should still match.
            let shared: f64 = words.intersection(theirs).map(|w| self.weight(w)).sum();
            let theirs_total: f64 = theirs.iter().map(|w| self.weight(w)).sum();
            let score = if shared > 0.0 { 2.0 * shared / (total + theirs_total) } else { 0.0 };
            let entry = best.entry(*category_id).or_insert((score, i));
            if score > entry.0 {
                *entry = (score, i);
            }
        }
        let mut ranked: Vec<(Uuid, f64, usize)> = best.into_iter().map(|(id, (score, i))| (id, score, i)).collect();
        // By score, then by example, so equal scores always rank the same way.
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.2.cmp(&b.2)));
        let (category_id, score, example) = *ranked.first()?;
        let contested = ranked.get(1).is_some_and(|second| second.1 >= score * AMBIGUOUS);
        (score >= MIN_SCORE && !contested).then_some(Suggestion { category_id, example, score })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GROCERIES: Uuid = Uuid::from_u128(1);
    const RESTAURANTS: Uuid = Uuid::from_u128(2);
    const SALARY: Uuid = Uuid::from_u128(3);

    fn examples() -> Vec<Example<'static>> {
        let out = |text, category_id| Example { text, debit: true, category_id };
        vec![
            out("COMPRA MB CARTAO **** 111* CONTINENTE BOM DIA   1000-001 LISB", GROCERIES),
            out("COMPRA MB CARTAO **** 111* PINGO DOCE AMOREIRAS 1070-103 LISB", GROCERIES),
            out("COMPRA MB CARTAO **** 111* TASCA DO ZE          3000-001 COIM", RESTAURANTS),
            out("COMPRA MB CARTAO **** 222* PIZZARIA ROMA        1000-200 LISB", RESTAURANTS),
            Example { text: "TRF CRED SEPA+ DE EMPRESA EXEMPLO SA", debit: false, category_id: SALARY },
        ]
    }

    #[test]
    fn suggests_the_category_of_the_most_similar_description() {
        let examples = examples();
        let suggester = Suggester::new(&examples);
        let suggestion = |text, debit| suggester.suggest(text, debit).map(|s| (s.category_id, s.example));

        // Another shop of a known chain, in another town and with another card.
        assert_eq!(
            suggestion("COMPRA MB CARTAO **** 333* CONTINENTE BOM DIA   4000-100 PORT", true),
            Some((GROCERIES, 0))
        );
        assert_eq!(suggestion("compra pingo doce telheiras", true), Some((GROCERIES, 1)), "case and layout");
        // The bank's own words and the town are not enough to go by.
        assert_eq!(suggestion("COMPRA MB CARTAO **** 111* LOJA NOVA          1000-001 LISB", true), None);
        assert_eq!(suggestion("LEVANTAMENTO MB CARTAO **** 111*", true), None);
        // Money in never takes a spending category, and the other way round.
        assert_eq!(suggestion("TRF CRED SEPA+ DE CONTINENTE BOM DIA", false), None);
        assert_eq!(suggestion("TRF CRED SEPA+ DE EMPRESA EXEMPLO LDA", false), Some((SALARY, 4)));
        assert_eq!(suggester.suggest("", true), None);
    }

    #[test]
    fn no_suggestion_when_two_categories_fit_equally() {
        let out = |text, category_id| Example { text, debit: true, category_id };
        let examples = [out("CAFE CENTRAL", RESTAURANTS), out("CAFE CENTRAL", GROCERIES)];
        assert_eq!(Suggester::new(&examples).suggest("CAFE CENTRAL", true), None);
        // One clear winner is suggested with a full score.
        let suggestion = Suggester::new(&examples[..1]).suggest("CAFE CENTRAL", true).unwrap();
        assert_eq!((suggestion.category_id, suggestion.score), (RESTAURANTS, 1.0));
    }
}
