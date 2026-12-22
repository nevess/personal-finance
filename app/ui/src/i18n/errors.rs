//! The backend's error messages are written once, in English (the CLI shows
//! them too). The ones people meet in the app are put into Portuguese here;
//! anything else is shown as it came, which beats hiding it.

/// (as the backend writes it, in Portuguese). `{}` stands for a name or
/// value, kept as it is and in the same order.
const PORTUGUESE: &[(&str, &str)] = &[
    // Accounts
    ("account name and institution are required", "o nome da conta e a instituição são obrigatórios"),
    ("an account named '{}' already exists", "já existe uma conta chamada '{}'"),
    ("that account no longer exists", "essa conta já não existe"),
    ("'{}' is not an ISO currency code like EUR", "'{}' não é um código de moeda ISO, como EUR"),
    (
        "'{}' is still in use ({}); only an unused account can be deleted",
        "'{}' ainda está em uso ({}); só uma conta sem uso pode ser apagada",
    ),
    ("account not found", "conta não encontrada"),
    // Rules
    ("the pattern is empty", "o texto da regra está vazio"),
    ("a rule needs a category", "uma regra precisa de uma categoria"),
    ("rule {} is invalid: {}", "a regra {} é inválida: {}"),
    (
        "built-in rules can't be changed; disable it and add your own",
        "as regras incluídas não podem ser alteradas; desative-a e crie a sua",
    ),
    ("that rule no longer exists", "essa regra já não existe"),
    // Categories
    ("category '{}' already exists there", "a categoria '{}' já existe aí"),
    ("invalid category name '{}'", "nome de categoria inválido: '{}'"),
    ("the parent category is archived", "a categoria principal está arquivada"),
    ("a category can't be moved inside itself", "uma categoria não pode ser movida para dentro de si própria"),
    (
        "built-in categories can't be deleted; archive it instead",
        "as categorias incluídas não podem ser apagadas; arquive-a",
    ),
    (
        "can't move transactions to the category being deleted",
        "não é possível mover os movimentos para a categoria que está a ser apagada",
    ),
    ("move or delete its sub-categories first", "mova ou apague primeiro as suas subcategorias"),
    (
        "this category was changed elsewhere in the meantime; reload and try again",
        "esta categoria foi entretanto alterada noutro local; recarregue e tente de novo",
    ),
    ("category not found", "categoria não encontrada"),
    ("parent category not found", "categoria principal não encontrada"),
    // Budgets
    ("'{}' isn't an expense category", "'{}' não é uma categoria de despesa"),
    ("a budget can't be negative", "um orçamento não pode ser negativo"),
    // Transactions
    ("transaction not found", "movimento não encontrado"),
    // Bank sync
    ("bank sync isn't set up yet", "a ligação ao banco ainda não está configurada"),
    ("the application id is required", "o id da aplicação é obrigatório"),
    (
        "the redirect address must start with https:// or http://",
        "o endereço de redirecionamento tem de começar por https:// ou http://",
    ),
    (
        "this address is from another or an already finished attempt; start connecting again",
        "este endereço é de outra tentativa ou de uma já concluída; comece a ligação de novo",
    ),
    (
        "that isn't the address the bank sent you to: copy the whole address, including everything after the '?'",
        "esse não é o endereço para onde o banco o enviou: copie o endereço completo, incluindo tudo depois do '?'",
    ),
    ("the bank didn't give access: {}", "o banco não deu acesso: {}"),
    ("'{}' is already linked to another bank account", "'{}' já está associada a outra conta do banco"),
    ("Enable Banking has no bank named '{}' in {}", "o Enable Banking não tem nenhum banco chamado '{}' em {}"),
    ("bank connection not found", "ligação ao banco não encontrada"),
    ("bank account not found", "conta do banco não encontrada"),
    ("only https addresses can be opened", "só é possível abrir endereços https"),
    // Import
    ("could not decode the file as {}", "não foi possível ler o ficheiro como {}"),
    ("invalid import format: {}", "formato de importação inválido: {}"),
    ("row {}: {}", "linha {}: {}"),
    ("reading {}", "a ler {}"),
    ("parsing {}", "a interpretar {}"),
];

/// The values `text` has where `pattern` has `{}`, if it is that message.
fn values<'a>(pattern: &str, text: &'a str) -> Option<Vec<&'a str>> {
    let mut pieces = pattern.split("{}");
    let mut rest = text.strip_prefix(pieces.next()?)?;
    let pieces: Vec<&str> = pieces.collect();
    let mut found = Vec::with_capacity(pieces.len());
    for (i, piece) in pieces.iter().enumerate() {
        // The last value runs to the end of what follows it.
        let at = if i + 1 == pieces.len() { rest.strip_suffix(piece)?.len() } else { rest.find(piece)? };
        found.push(&rest[..at]);
        rest = &rest[at + piece.len()..];
    }
    rest.is_empty().then_some(found)
}

/// `message` in Portuguese when it is one of the known ones.
pub fn portuguese(message: &str) -> String {
    for (english, portuguese) in PORTUGUESE {
        if let Some(found) = values(english, message) {
            let mut found = found.into_iter();
            let pieces: Vec<&str> = portuguese.split("{}").collect();
            let mut out = String::new();
            for (i, piece) in pieces.iter().enumerate() {
                out.push_str(piece);
                if i + 1 < pieces.len() {
                    out.push_str(found.next().unwrap_or_default());
                }
            }
            return out;
        }
    }
    message.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_messages_are_translated() {
        assert_eq!(portuguese("the pattern is empty"), "o texto da regra está vazio");
        assert_eq!(
            portuguese("an account named 'Conta Ordem' already exists"),
            "já existe uma conta chamada 'Conta Ordem'"
        );
        assert_eq!(
            portuguese("'Conta' is still in use (2 transactions, 1 imports); only an unused account can be deleted"),
            "'Conta' ainda está em uso (2 transactions, 1 imports); só uma conta sem uso pode ser apagada"
        );
        assert_eq!(portuguese("row 12: no date"), "linha 12: no date");
        // Not a known message, or only the start of one: left alone.
        assert_eq!(portuguese("disk full"), "disk full");
        assert_eq!(portuguese("the pattern is empty, mostly"), "the pattern is empty, mostly");
    }

    #[test]
    fn translations_keep_every_value() {
        for (english, portuguese) in PORTUGUESE {
            assert_eq!(english.matches("{}").count(), portuguese.matches("{}").count(), "{english}");
        }
    }
}
