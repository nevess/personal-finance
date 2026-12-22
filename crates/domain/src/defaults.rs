//! The category tree and starter rules a new database is seeded with. Both
//! are ordinary data afterwards: the user can edit or delete them.
//!
//! IDs are deterministic (UUID v5 of the path / rule), so two app instances
//! seeding the same shared database at once insert the same rows, and the
//! second insert is a no-op.

use uuid::Uuid;

use crate::{CategoryKind, Direction, MatchField, MatchOp};

const NAMESPACE: Uuid = Uuid::from_u128(0x6f1c_2a3e_8b4d_4c5f_9a7e_1d2b_3c4d_5e6f);

/// Separator between levels in a category path.
pub const PATH_SEPARATOR: &str = " > ";

pub struct DefaultCategory {
    /// e.g. "Alimentação > Supermercado". The parent must be listed first.
    pub path: &'static str,
    pub kind: CategoryKind,
    /// e-Fatura / IRS deduction group, where one applies.
    pub irs_category: Option<&'static str>,
}

impl DefaultCategory {
    pub fn id(&self) -> Uuid {
        category_id(self.path)
    }

    pub fn name(&self) -> &'static str {
        self.path.rsplit(PATH_SEPARATOR).next().unwrap_or(self.path)
    }

    pub fn parent_id(&self) -> Option<Uuid> {
        self.path.rsplit_once(PATH_SEPARATOR).map(|(parent, _)| category_id(parent))
    }
}

pub fn category_id(path: &str) -> Uuid {
    Uuid::new_v5(&NAMESPACE, format!("category:{path}").as_bytes())
}

/// Deterministic id for the group linking the two legs of a transfer.
pub fn transfer_group_id(debit: Uuid, credit: Uuid) -> Uuid {
    Uuid::new_v5(&NAMESPACE, format!("transfer:{debit}:{credit}").as_bytes())
}

macro_rules! categories {
    ($($path:literal $kind:ident $(irs = $irs:literal)?;)+) => {
        &[$(DefaultCategory {
            path: $path,
            kind: CategoryKind::$kind,
            irs_category: categories!(@irs $($irs)?),
        }),+]
    };
    (@irs) => { None };
    (@irs $irs:literal) => { Some($irs) };
}

pub const CATEGORIES: &[DefaultCategory] = categories! {
    "Casa" Expense;
    "Casa > Renda e prestação" Expense irs = "habitacao";
    "Casa > Condomínio" Expense;
    "Casa > Eletricidade e gás" Expense;
    "Casa > Água" Expense;
    "Casa > Telecomunicações" Expense;
    "Casa > Manutenção e obras" Expense;
    "Alimentação" Expense;
    "Alimentação > Supermercado" Expense;
    "Alimentação > Restauração" Expense irs = "iva_restauracao";
    "Alimentação > Café e pastelaria" Expense irs = "iva_restauracao";
    "Transportes" Expense;
    "Transportes > Combustível" Expense;
    "Transportes > Portagens e estacionamento" Expense;
    "Transportes > Transportes públicos" Expense irs = "iva_passes";
    "Transportes > Táxi e TVDE" Expense;
    "Transportes > Manutenção automóvel" Expense irs = "iva_oficinas";
    "Transportes > Seguro automóvel" Expense;
    "Saúde" Expense irs = "saude";
    "Saúde > Farmácia" Expense irs = "saude";
    "Saúde > Consultas e exames" Expense irs = "saude";
    "Saúde > Ótica" Expense irs = "saude";
    "Saúde > Seguro de saúde" Expense irs = "saude";
    "Educação" Expense irs = "educacao";
    "Lazer" Expense;
    "Lazer > Desporto e ginásio" Expense;
    "Lazer > Cultura e espetáculos" Expense;
    "Lazer > Viagens e alojamento" Expense;
    "Compras" Expense;
    "Compras > Vestuário e calçado" Expense;
    "Compras > Casa e decoração" Expense;
    "Compras > Eletrónica" Expense;
    "Compras > Outras compras" Expense;
    "Cuidados pessoais" Expense irs = "iva_cabeleireiros";
    "Subscrições" Expense;
    "Impostos e taxas" Expense;
    "Comissões bancárias" Expense;
    "Levantamentos" Expense;
    "Pagamentos a pessoas" Expense;
    "Rendimentos" Income;
    "Rendimentos > Salário" Income;
    "Rendimentos > Reembolsos" Income;
    "Rendimentos > Juros" Income;
    "Rendimentos > Outros rendimentos" Income;
    "Transferências" Transfer;
    "Ignorar" Ignore;
};

pub struct DefaultRule {
    pub category: &'static str,
    pub field: MatchField,
    pub op: MatchOp,
    pub pattern: &'static str,
    pub direction: Direction,
    /// Lower runs first. Built-ins use 900 (specific) and 1000 (general) so
    /// user rules (default 100) always win.
    pub priority: i32,
}

impl DefaultRule {
    pub fn id(&self) -> Uuid {
        Uuid::new_v5(
            &NAMESPACE,
            format!("rule:{}:{}:{}:{}:{}", self.category, self.field, self.op, self.pattern, self.direction).as_bytes(),
        )
    }

    pub fn category_id(&self) -> Uuid {
        category_id(self.category)
    }
}

/// Expense rules only match money out, income rules only money in, so e.g. a
/// salary from a company whose name contains "EDP" is not electricity.
fn expand(
    category: &'static str,
    direction: Direction,
    op: MatchOp,
    priority: i32,
    patterns: &[&'static str],
) -> impl Iterator<Item = DefaultRule> {
    patterns.iter().map(move |pattern| DefaultRule {
        category,
        field: MatchField::Description,
        op,
        pattern,
        direction,
        priority,
    })
}

pub fn rules() -> Vec<DefaultRule> {
    use Direction::{Credit, Debit};
    use MatchOp::{Contains, StartsWith, Word};

    let mut rules: Vec<DefaultRule> = Vec::new();
    let mut add = |category, direction, op, priority, patterns: &[&'static str]| {
        rules.extend(expand(category, direction, op, priority, patterns));
    };

    // Specific patterns that would otherwise be caught by a more general rule.
    add("Alimentação > Restauração", Debit, Word, 900, &["UBER EATS", "BOLT FOOD"]);
    add("Casa > Eletricidade e gás", Debit, Word, 900, &["GALP POWER", "MEO ENERGIA"]);
    add("Lazer > Cultura e espetáculos", Debit, Word, 900, &["CINEMAS NOS", "UCI CINEMAS"]);
    add("Compras > Casa e decoração", Debit, Word, 900, &["ZARA HOME"]);
    add("Subscrições", Debit, Word, 900, &["AMAZON PRIME", "PRIME VIDEO"]);
    add("Comissões bancárias", Debit, Word, 900, &["IMPOSTO SELO", "IMP SELO"]);

    add(
        "Alimentação > Supermercado",
        Debit,
        Word,
        1000,
        &[
            "CONTINENTE",
            "PINGO DOCE",
            "LIDL",
            "ALDI",
            "MINIPRECO",
            "INTERMARCHE",
            "AUCHAN",
            "MERCADONA",
            "SPAR",
            "LECLERC",
            "MEU SUPER",
            "AMANHECER",
        ],
    );
    add(
        "Alimentação > Restauração",
        Debit,
        Word,
        1000,
        &["RESTAURANTE", "MCDONALDS", "BURGER KING", "TELEPIZZA", "PIZZA HUT", "KFC", "GLOVO", "VITAMINAS"],
    );
    add("Alimentação > Café e pastelaria", Debit, Word, 1000, &["PADARIA", "PASTELARIA", "CAFE", "CONFEITARIA"]);
    add("Transportes > Combustível", Debit, Word, 1000, &["GALP", "REPSOL", "CEPSA", "PRIO", "BP"]);
    add(
        "Transportes > Portagens e estacionamento",
        Debit,
        Word,
        1000,
        &["VIA VERDE", "BRISA", "EMPARK", "SABA", "TELPARK", "EMEL"],
    );
    add(
        "Transportes > Transportes públicos",
        Debit,
        Word,
        1000,
        &["CP", "COMBOIOS DE PORTUGAL", "METRO", "CARRIS", "NAVEGANTE", "FERTAGUS", "REDE EXPRESSOS", "FLIXBUS"],
    );
    add("Transportes > Táxi e TVDE", Debit, Word, 1000, &["UBER", "BOLT", "FREE NOW", "TAXI"]);
    add(
        "Transportes > Manutenção automóvel",
        Debit,
        Word,
        1000,
        &["OFICINA", "PNEUS", "MIDAS", "NORAUTO", "CARGLASS", "INSPECAO"],
    );
    add(
        "Casa > Eletricidade e gás",
        Debit,
        Word,
        1000,
        &["EDP", "ENDESA", "IBERDROLA", "GOLDENERGY", "LUZBOA", "COOPERNICO"],
    );
    add("Casa > Água", Debit, Word, 1000, &["AGUAS DO", "AGUAS DA", "AGUAS DE", "SMAS", "EPAL", "INDAQUA", "BE WATER"]);
    add("Casa > Telecomunicações", Debit, Word, 1000, &["MEO", "NOS", "VODAFONE", "NOWO", "DIGI"]);
    add("Saúde > Farmácia", Debit, Word, 1000, &["FARMACIA", "PARAFARMACIA", "WELLS"]);
    add(
        "Saúde > Consultas e exames",
        Debit,
        Word,
        1000,
        &[
            "CLINICA",
            "HOSPITAL",
            "CUF",
            "LUZ SAUDE",
            "LUSIADAS",
            "LABORATORIO",
            "DENTISTA",
            "MEDICINA DENTARIA",
            "UNILABS",
            "GERMANO DE SOUSA",
        ],
    );
    add("Saúde > Seguro de saúde", Debit, Word, 1000, &["MULTICARE", "MEDIS", "ADVANCECARE"]);
    add(
        "Lazer > Desporto e ginásio",
        Debit,
        Word,
        1000,
        &["DECATHLON", "FITNESS", "GINASIO", "GYM", "SOLINCA", "HOLMES PLACE"],
    );
    add("Lazer > Cultura e espetáculos", Debit, Word, 1000, &["CINEMA", "CINEMAS", "TICKETLINE", "BOL"]);
    add(
        "Lazer > Viagens e alojamento",
        Debit,
        Word,
        1000,
        &["ANA AEROPORTOS", "RYANAIR", "TAP", "EASYJET", "VUELING", "BOOKING", "AIRBNB", "HOTEL"],
    );
    add(
        "Compras > Vestuário e calçado",
        Debit,
        Word,
        1000,
        &[
            "PRIMARK",
            "ZARA",
            "BERSHKA",
            "PULL&BEAR",
            "MANGO",
            "H&M",
            "C&A",
            "SPRINGFIELD",
            "SFERA",
            "LEFTIES",
            "STRADIVARIUS",
            "MASSIMO DUTTI",
            "SPORT ZONE",
        ],
    );
    add(
        "Compras > Casa e decoração",
        Debit,
        Word,
        1000,
        &["IKEA", "LEROY MERLIN", "AKI", "BRICOMARCHE", "MAXMAT", "JYSK"],
    );
    add(
        "Compras > Eletrónica",
        Debit,
        Word,
        1000,
        &["WORTEN", "FNAC", "MEDIA MARKT", "RADIO POPULAR", "PCDIGA", "GLOBAL DATA"],
    );
    add("Compras > Outras compras", Debit, Word, 1000, &["AMAZON", "AMZN", "ALIEXPRESS", "TEMU", "SHEIN"]);
    add(
        "Cuidados pessoais",
        Debit,
        Word,
        1000,
        &["CABELEIREIRO", "BARBEARIA", "BARBER", "PRIMOR", "SEPHORA", "DOUGLAS"],
    );
    add(
        "Subscrições",
        Debit,
        Word,
        1000,
        &[
            "NETFLIX",
            "SPOTIFY",
            "DISNEY",
            "HBO",
            "APPLE.COM",
            "ICLOUD",
            "GOOGLE",
            "YOUTUBE",
            "MICROSOFT",
            "PLAYSTATION",
            "XBOX",
            "STEAM",
        ],
    );
    add(
        "Impostos e taxas",
        Debit,
        Word,
        1000,
        &["AUTORIDADE TRIBUTARIA", "PORTAL DAS FINANCAS", "IUC", "IMI", "SEGURANCA SOCIAL", "SEG SOCIAL"],
    );
    add("Comissões bancárias", Debit, Word, 1000, &["COMISSAO", "COMIS", "MANUTENCAO CONTA", "MANUTENCAO DE CONTA"]);
    // "COM S/ TRF IMEDIATA...": the commission on a transfer.
    add("Comissões bancárias", Debit, StartsWith, 1000, &["COM S/"]);
    add("Levantamentos", Debit, StartsWith, 1000, &["LEVANTAMENTO", "LEV "]);
    add("Rendimentos > Salário", Credit, Word, 1000, &["SALARIO", "ORDENADO", "VENCIMENTO"]);
    add("Rendimentos > Reembolsos", Credit, Word, 1000, &["REEMBOLSO", "DEVOLUCAO", "ESTORNO"]);
    add("Rendimentos > Juros", Credit, Word, 1000, &["JUROS"]);

    // Common abbreviations and shop types seen in card terminal names.
    add(
        "Alimentação > Restauração",
        Debit,
        Word,
        1000,
        &["REST", "SNACK BAR", "CHURRASQUEIRA", "PIZZARIA", "TASCA", "MARISQUEIRA", "SUSHI", "TABERNA"],
    );
    add("Alimentação > Café e pastelaria", Debit, Word, 1000, &["PAST", "CAFETARIA", "GELATARIA"]);
    add("Alimentação > Supermercado", Debit, Word, 1000, &["FRUTARIA", "MERCEARIA", "TALHO", "PEIXARIA"]);
    add("Saúde > Ótica", Debit, Contains, 1000, &["OPTICA", "OTICA", "OCULISTA"]);
    add(
        "Educação",
        Debit,
        Word,
        1000,
        &["UNIV", "UNIVERSIDADE", "ESCOLA", "COLEGIO", "PROPINAS", "POLITECNICO", "INFANTARIO", "CRECHE"],
    );
    add("Compras > Vestuário e calçado", Debit, Word, 1000, &["SKECHERS", "NIKE", "ADIDAS", "SALSA", "PARFOIS"]);
    add(
        "Compras > Outras compras",
        Debit,
        Word,
        1000,
        &["TOYS R US", "FLYING TIGER", "TIGER", "NORMAL", "ACTION", "FLORISTA", "CTT", "PAPELARIA"],
    );
    add("Cuidados pessoais", Debit, Word, 1000, &["PERFUMES & COMPANHIA", "KIKO", "NOTINO"]);
    // Visa Direct card top-ups (e.g. Revolut): money moving to another account of mine.
    add("Transferências", Direction::Any, StartsWith, 900, &["TRANSACAO VISA ORDEM CLIENTE"]);
    // The other side of it: the account that was topped up says so in its
    // operation code. The money came from an account or card of mine.
    rules.push(DefaultRule {
        category: "Transferências",
        field: MatchField::OperationType,
        op: MatchOp::Equals,
        pattern: "TOPUP",
        direction: Credit,
        priority: 900,
    });

    // Novo Banco's own code for ATM withdrawals.
    rules.push(DefaultRule {
        category: "Levantamentos",
        field: MatchField::OperationType,
        op: MatchOp::Equals,
        pattern: "LEV",
        direction: Debit,
        priority: 1000,
    });
    rules
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn categories_are_consistent() {
        let mut seen = HashSet::new();
        for c in CATEGORIES {
            if let Some(parent) = c.parent_id() {
                assert!(seen.contains(&parent), "parent of '{}' must come first", c.path);
                let parent = CATEGORIES.iter().find(|p| p.id() == parent).unwrap();
                assert_eq!(parent.kind, c.kind, "'{}' must have its parent's kind", c.path);
            }
            assert!(seen.insert(c.id()), "duplicate '{}'", c.path);
        }
        assert_eq!(CATEGORIES[1].name(), "Renda e prestação");
    }

    #[test]
    fn rules_point_to_existing_categories_and_are_unique() {
        let categories: HashSet<Uuid> = CATEGORIES.iter().map(DefaultCategory::id).collect();
        let mut ids = HashSet::new();
        for r in rules() {
            assert!(categories.contains(&r.category_id()), "unknown category '{}'", r.category);
            assert!(ids.insert(r.id()), "duplicate rule '{}'", r.pattern);
        }
    }
}
