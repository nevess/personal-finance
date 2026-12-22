//! Bank descriptions are noisy: card masks, postal codes, padded columns,
//! direct-debit references. This turns them into something rules and
//! merchant memory can work with.

use std::sync::LazyLock;

use regex::Regex;

/// Uppercase and strip Portuguese accents: `Descrição` → `DESCRICAO`.
pub fn fold(text: &str) -> String {
    text.chars()
        .flat_map(char::to_uppercase)
        .map(|c| match c {
            'Á' | 'À' | 'Â' | 'Ã' | 'Ä' => 'A',
            'É' | 'È' | 'Ê' | 'Ë' => 'E',
            'Í' | 'Ì' | 'Î' | 'Ï' => 'I',
            'Ó' | 'Ò' | 'Ô' | 'Õ' | 'Ö' => 'O',
            'Ú' | 'Ù' | 'Û' | 'Ü' => 'U',
            'Ç' => 'C',
            'Ñ' => 'N',
            other => other,
        })
        .collect()
}

fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The description used by rules: folded, whitespace collapsed.
pub fn normalise_description(raw: &str) -> String {
    collapse_whitespace(&fold(raw))
}

/// Known description shapes. The `m` group is the merchant/counterparty; a
/// pattern without it means "recognised, but there is no merchant" (e.g. ATM).
static SHAPES: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        // From the bank's API, the card is three digits and the columns are
        // fixed: COMPRA MB CARTAO      529  <merchant, 20 wide><location>.
        // The location can follow with no space, so the width is what counts.
        r"^COMPRA\s+(?:MB\s*WAY\s+|MB\s+)?CARTAO\s+\d{3,4}\s{1,2}(?P<m>.{1,20})",
        // COMPRA MB CARTAO **** 111* LOJA   1000-001 CIDADE / COMPRA MBWAY CARTAO ****111* ...
        r"^COMPRA\s+(?:MB\s*WAY\s+|MB\s+)?CARTAO\s*(?:\*+\s*)+\d*\*?\s*(?P<m>.*)$",
        // PAGAMENTO BAIXO VALOR CARTAO **** **** ****222*
        r"^PAGAMENTO\s+BAIXO\s+VALOR\b",
        r"^LEV(?:ANTAMENTO)?\b",
        // COBRANCA SDD EDP COMERCIAL-COMER ADC 00000000000001
        r"^COBRANCA\s+SDD\s+(?P<m>.*?)(?:\s+ADC\s+\S+)?\s*$",
        // TRF IMEDIATA C/CARTAO (MBWAY)-APP TERCEIROS P/ NAME (or -APP PROPRIA: the bank's own app)
        r"^TRF\s+IMEDIATA\s+C/CARTAO\s+\(MB\s*WAY\)\S*\s+(?:TERCEIROS|PROPRIA)\s+P/\s*(?P<m>.*)$",
        // TRANSACAO VISA ORDEM CLIENTE CARTAO ****111* Revolut  9637 (card top-up)
        // (from the API: ... CARTAO 529 Revolut 9637)
        r"^TRANSACAO\s+VISA\s+ORDEM\s+CLIENTE\s+CARTAO\s*(?:(?:\*+\s*)+\d*\*?|\d{3,4}\s)\s*(?P<m>.*?)(?:\s+\d{4})?\s*$",
        // TRANSFERENCIA MBWAY PARA 912345678
        r"^TRANSFERENCIA\s+MB\s*WAY\s+(?:PARA|DE)\s+(?P<m>.*)$",
        // TRANSFERENCIA CONTA SERVICO DE 0006 1111 2222
        r"^TRANSFERENCIA\s+CONTA\s+SERVICO\s+(?:DE|PARA)\s+(?P<m>.*)$",
        // TRF CRED SEPA+ DE EMPRESA / TRF IMEDIATA SEPA+ PARA NAME
        r"^TRF\s+(?:CRED\s+)?(?:IMEDIATA\s+)?SEPA\+?\s+(?:DE|PARA)\s+(?P<m>.*)$",
        r"^(?:TRF|TRANSF|TRANSFERENCIA)\s+(?:.*?\s)?(?:P/|PARA|DE)\s+(?P<m>.*)$",
        r"^PAG(?:AMENTO)?\.?\s+(?:DE\s+)?SERV(?:ICOS)?\.?\s+(?P<m>.*)$",
        r"^(?:DD|DEB(?:ITO)?\.?\s+DIRECTO)\s+(?P<m>.*)$",
        // A card purchase in another currency or abroad, from the API:
        // NETFLIX INTERNATIONAL 12,99 EUR CARTAO     326
        r"^(?P<m>.+?)\s+[\d.]+,\d{2}\s+[A-Z]{3}\s+CARTAO\s+\d{3,4}\s*$",
        // PAGAMENTO TRANSFERENCIA DE EMPRESA
        r"^PAGAMENTO\s+TRANSFERENCIA\s+(?:DE|PARA)\s+(?P<m>.*)$",
        // Generic card purchase: COMPRA 1234 LOJA CIDADE
        r"^COMPRA\s+(?:\d{4}\s+)?(?P<m>.*)$",
    ]
    .iter()
    .map(|p| Regex::new(p).expect("valid built-in pattern"))
    .collect()
});

static POSTAL_CODE_AND_REST: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\s\d{4}-\d{3}(?:\s.*)?$").expect("valid pattern"));
static TRAILING_NOISE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:\s+(?:CONTACTLESS|S\.?\s?A\.?|LDA\.?|UNIPESSOAL|SGPS|S\.?L\.?))+\s*$").expect("valid pattern")
});

/// The merchant or counterparty named in a description, if it has a known
/// shape. `None` when unrecognised or when there is no merchant (ATM, etc.).
pub fn extract_merchant(raw: &str) -> Option<String> {
    let folded = fold(raw.trim());
    let captures = SHAPES.iter().find_map(|re| re.captures(&folded))?;
    let candidate = captures.name("m")?.as_str();

    // Card terminals pad the merchant name to a fixed width, then add the
    // location: cut at the first run of 3+ spaces.
    let candidate = candidate.split("   ").next().unwrap_or_default();
    let candidate = POSTAL_CODE_AND_REST.replace(candidate, "");
    let candidate = TRAILING_NOISE.replace(&candidate, "");
    let merchant = collapse_whitespace(&candidate).trim_matches(|c: char| "-.,*/ ".contains(c)).to_owned();
    (!merchant.is_empty()).then_some(merchant)
}

/// Operation codes with which a bank says "a card payment", for banks whose
/// description of one is simply the merchant's name (Revolut).
const CARD_PAYMENTS: &[&str] = &["CARD_PAYMENT", "CARD_REFUND"];

static REFUND_PREFIX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^REFUND\s+FROM\s+").expect("valid pattern"));
static TRAILING_NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+\d+$").expect("valid pattern"));

/// The merchant of a transaction: the one its description names in a shape
/// we know, or, when the bank says it is a card payment and the description
/// is none of those shapes, the description itself. A refund gets the
/// merchant it came back from, and a trailing number (a branch, an order)
/// is dropped, so the same shop is the same merchant.
pub fn merchant_of(raw: &str, operation_type: Option<&str>) -> Option<String> {
    if let Some(merchant) = extract_merchant(raw) {
        return Some(merchant);
    }
    if !operation_type.is_some_and(|code| CARD_PAYMENTS.contains(&code.trim())) {
        return None;
    }
    let name = normalise_description(raw);
    let name = REFUND_PREFIX.replace(&name, "");
    let name = TRAILING_NUMBER.replace(&name, "");
    let name = name.trim_matches(|c: char| "-.,*/ ".contains(c));
    (!name.is_empty()).then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(raw: &str) -> Option<String> {
        extract_merchant(raw)
    }

    #[test]
    fn folds_accents_and_case() {
        assert_eq!(fold("Descrição Água çÃo"), "DESCRICAO AGUA CAO");
        assert_eq!(normalise_description("  TRF   Salário\t x "), "TRF SALARIO X");
    }

    #[test]
    fn novo_banco_card_purchases() {
        assert_eq!(m("COMPRA MB CARTAO **** 111* LOJA & FILHOS       1000-001 LISB").as_deref(), Some("LOJA & FILHOS"));
        assert_eq!(
            m("COMPRA MB CARTAO ****111* Exemplo Services SA        Lisboa").as_deref(),
            Some("EXEMPLO SERVICES")
        );
        assert_eq!(m("COMPRA MBWAY CARTAO **** 111* ANA AEROPORTOS      LISBOA").as_deref(), Some("ANA AEROPORTOS"));
        assert_eq!(m("COMPRA MB CARTAO ****222* PRIMARK COIMBRA          COIMBRA").as_deref(), Some("PRIMARK COIMBRA"));
        assert_eq!(m("COMPRA MB CARTAO **** 222* FARMACIA CENTRAL 1000-002 LISB").as_deref(), Some("FARMACIA CENTRAL"));
        assert_eq!(m("PAGAMENTO BAIXO VALOR CARTAO **** **** ****222*"), None);
        assert_eq!(m("LEVANTAMENTO MB CARTAO **** 111*"), None);
    }

    #[test]
    fn card_purchases_from_the_bank_api() {
        // Three card digits, then the merchant in a column 20 wide.
        assert_eq!(m("COMPRA MB CARTAO      529  LOJA EXEMPLO        3000-001 COIM").as_deref(), Some("LOJA EXEMPLO"));
        assert_eq!(
            m("COMPRA MB CARTAO      326  FRUTAS EXEMPLO LDA  ESTRADA NACIO").as_deref(),
            Some("FRUTAS EXEMPLO")
        );
        assert_eq!(
            m("COMPRA MB CARTAO      529  A1 - CENTRO SHOP    LJ L-035 - LE").as_deref(),
            Some("A1 - CENTRO SHOP")
        );
        // A name that fills the column runs straight into the location.
        assert_eq!(
            m("COMPRA MB CARTAO      529  RESTAURANTE EXEMPLOSN 22 RCH DRT").as_deref(),
            Some("RESTAURANTE EXEMPLOS")
        );
        assert_eq!(m("COMPRA MBWAY CARTAO 529  Café Exemplo        LISBOA").as_deref(), Some("CAFE EXEMPLO"));
        assert_eq!(m("TRANSACAO VISA ORDEM CLIENTE CARTAO 529 Revolut 0458").as_deref(), Some("REVOLUT"));
        assert_eq!(m("PAGAMENTO BAIXO VALOR CARTAO 529"), None);
    }

    #[test]
    fn card_purchases_abroad_and_named_payments() {
        assert_eq!(m("STREAMING EXEMPLO     12,99 EUR CARTAO     326").as_deref(), Some("STREAMING EXEMPLO"));
        assert_eq!(m("viagens1151376708    1.990,31 EUR CARTAO     326").as_deref(), Some("VIAGENS1151376708"));
        assert_eq!(m("PAGAMENTO TRANSFERENCIA DE SEGUROS EXEMPLO").as_deref(), Some("SEGUROS EXEMPLO"));
        assert_eq!(m("COMISSAO PROC. TRANSACAO INTERNACIONAL CARTAO     326"), None, "a fee, not a purchase");
    }

    #[test]
    fn a_card_payment_described_by_the_merchant_alone() {
        let card = |raw| merchant_of(raw, Some("CARD_PAYMENT"));
        assert_eq!(card("Loja Exemplo").as_deref(), Some("LOJA EXEMPLO"));
        assert_eq!(card("www.exemplo.pt").as_deref(), Some("WWW.EXEMPLO.PT"));
        // The same hotel, whatever the room; the same shop, whatever the order.
        assert_eq!(card("Hotel Exemplo 6").as_deref(), Some("HOTEL EXEMPLO"));
        assert_eq!(card("Jogos.com 4259522").as_deref(), Some("JOGOS.COM"));
        // A refund belongs to the merchant it came back from.
        assert_eq!(merchant_of("Refund from Loja Exemplo", Some("CARD_REFUND")).as_deref(), Some("LOJA EXEMPLO"));
        // A known shape still wins, and other kinds of movement get no guess.
        assert_eq!(
            card("COMPRA MB CARTAO **** 111* LOJA & FILHOS       1000-001 LISB").as_deref(),
            Some("LOJA & FILHOS")
        );
        assert_eq!(merchant_of("Top-Up by *1234", Some("TOPUP")), None);
        assert_eq!(merchant_of("To Instant Access Savings", Some("TRANSFER")), None);
        assert_eq!(merchant_of("Loja Exemplo", None), None);
    }

    #[test]
    fn direct_debits_and_transfers() {
        assert_eq!(m("COBRANCA SDD AGUAS DO NORTE   ADC 00000000002").as_deref(), Some("AGUAS DO NORTE"));
        assert_eq!(m("COBRANCA SDD EDP COMERCIAL-COMER ADC 00000000000001").as_deref(), Some("EDP COMERCIAL-COMER"));
        assert_eq!(m("TRF IMEDIATA C/CARTAO (MBWAY)-APP TERCEIROS P/ JOANA EXEMPLO").as_deref(), Some("JOANA EXEMPLO"));
        assert_eq!(m("TRF IMEDIATA C/CARTAO (MBWAY)-APP PROPRIA P/ JOANA EXEMPLO").as_deref(), Some("JOANA EXEMPLO"));
        assert_eq!(m("TRANSACAO VISA ORDEM CLIENTE CARTAO ****111* Revolut  9637").as_deref(), Some("REVOLUT"));
        assert_eq!(
            m("COMPRA CARTAO **** 222* TOYS R US COIMBRA   3000-001 COIMBRA").as_deref(),
            Some("TOYS R US COIMBRA")
        );
        assert_eq!(m("TRANSFERENCIA MBWAY PARA 912345678").as_deref(), Some("912345678"));
        assert_eq!(m("TRANSFERENCIA CONTA SERVICO DE 0006 1111 2222").as_deref(), Some("0006 1111 2222"));
        assert_eq!(m("TRF CRED SEPA+ DE Exemplo Consulting. SA-EDP").as_deref(), Some("EXEMPLO CONSULTING. SA-EDP"));
        assert_eq!(m("TRF IMEDIATA SEPA+ PARA ENG FULANO DE TAL").as_deref(), Some("ENG FULANO DE TAL"));
        assert_eq!(m("TRF SALARIO EMPRESA XPTO"), None, "no from/to marker");
    }

    #[test]
    fn generic_shapes() {
        assert_eq!(m("COMPRA 1234 CONTINENTE LISBOA CONTACTLESS").as_deref(), Some("CONTINENTE LISBOA"));
        assert_eq!(m("PAG SERV VIA VERDE").as_deref(), Some("VIA VERDE"));
        assert_eq!(m("DD EDP COMERCIAL 123456789").as_deref(), Some("EDP COMERCIAL 123456789"));
        assert_eq!(m("JUROS CREDORES"), None);
    }
}
