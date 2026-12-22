//! Bank connections (consents) and the bank accounts they give access to.
//! When to sync, and what to do with errors, is decided in the service crate.

use chrono::{DateTime, NaiveDate, Utc};
use pf_domain::ImportSource;
use sea_orm::sea_query::Expr;
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, ColumnTrait, Condition, EntityTrait, QueryFilter, QueryOrder, TransactionTrait,
};
use uuid::Uuid;

use crate::entities::{account, bank_account, bank_connection, import_batch, txn};
use crate::store::{Result, Store, StoreError, parse_column};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BankConnectionRecord {
    pub id: Uuid,
    pub bank_name: String,
    pub bank_country: String,
    /// `None`: never authorised, or the consent ended.
    pub session_id: Option<String>,
    pub valid_until: Option<DateTime<Utc>>,
    pub accounts: Vec<BankAccountRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BankAccountRecord {
    pub id: Uuid,
    /// Id in the current session; `None` if the bank no longer shares it.
    pub uid: Option<String>,
    pub name: String,
    /// `…1234`: end of the IBAN, or of the number for a card.
    pub iban_masked: Option<String>,
    pub is_card: bool,
    pub currency: String,
    /// Our account that receives the transactions.
    pub account_id: Option<Uuid>,
    pub last_synced_at: Option<DateTime<Utc>>,
    pub next_sync_at: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    /// Only transactions from this day on are wanted; `None` = all.
    pub start_date: Option<NaiveDate>,
}

#[derive(Debug, Clone)]
pub struct NewBankAccount {
    /// Identifies the account across consents.
    pub identification_hash: String,
    pub uid: Option<String>,
    pub name: String,
    /// `…1234`: end of the IBAN, or of the number for a card.
    pub iban_masked: Option<String>,
    pub is_card: bool,
    pub currency: String,
}

/// What deduplication needs to know about a stored transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredTxn {
    pub booking_date: NaiveDate,
    pub amount_minor: i64,
    pub fingerprint: String,
    pub source: ImportSource,
}

fn account_record(a: bank_account::Model) -> BankAccountRecord {
    BankAccountRecord {
        id: a.id,
        uid: a.uid,
        name: a.name,
        iban_masked: a.iban_masked,
        is_card: a.is_card,
        currency: a.currency,
        account_id: a.account_id,
        last_synced_at: a.last_synced_at,
        next_sync_at: a.next_sync_at,
        last_error: a.last_error,
        start_date: a.start_date,
    }
}

impl Store {
    /// All connections with their accounts, including ones whose first
    /// authorisation was never finished (no session, no accounts).
    pub async fn list_bank_connections(&self) -> Result<Vec<BankConnectionRecord>> {
        let mut accounts = bank_account::Entity::find().order_by_asc(bank_account::Column::Name).all(&self.db).await?;
        Ok(bank_connection::Entity::find()
            .order_by_asc(bank_connection::Column::BankName)
            .order_by_asc(bank_connection::Column::Id)
            .all(&self.db)
            .await?
            .into_iter()
            .map(|c| BankConnectionRecord {
                accounts: accounts.extract_if(.., |a| a.connection_id == c.id).map(account_record).collect(),
                id: c.id,
                bank_name: c.bank_name,
                bank_country: c.bank_country,
                session_id: c.session_id,
                valid_until: c.valid_until,
            })
            .collect())
    }

    /// Records that the user was sent to the bank. `state` recognises the answer.
    pub async fn start_bank_connection(&self, bank_name: &str, bank_country: &str, state: &str) -> Result<Uuid> {
        let now = Utc::now();
        // Attempts abandoned at the bank's page.
        bank_connection::Entity::delete_many()
            .filter(bank_connection::Column::SessionId.is_null())
            .filter(bank_connection::Column::ValidUntil.is_null())
            .filter(bank_connection::Column::CreatedAt.lt(now - chrono::Duration::days(1)))
            .exec(&self.db)
            .await?;
        let id = Uuid::now_v7();
        bank_connection::ActiveModel {
            id: Set(id),
            bank_name: Set(bank_name.to_owned()),
            bank_country: Set(bank_country.to_owned()),
            auth_state: Set(Some(state.to_owned())),
            session_id: Set(None),
            valid_until: Set(None),
            created_at: Set(now),
            updated_at: Set(now),
        }
        .insert(&self.db)
        .await?;
        Ok(id)
    }

    /// Same for renewing the consent of an existing connection.
    pub async fn restart_bank_connection(&self, id: Uuid, state: &str) -> Result<()> {
        let updated = bank_connection::Entity::update_many()
            .col_expr(bank_connection::Column::AuthState, Expr::value(state))
            .col_expr(bank_connection::Column::UpdatedAt, Expr::value(Utc::now()))
            .filter(bank_connection::Column::Id.eq(id))
            .exec(&self.db)
            .await?;
        if updated.rows_affected == 0 {
            return Err(StoreError::Invalid("bank connection not found".into()));
        }
        Ok(())
    }

    pub async fn find_bank_connection_by_state(&self, state: &str) -> Result<Option<Uuid>> {
        Ok(bank_connection::Entity::find()
            .filter(bank_connection::Column::AuthState.eq(state))
            .one(&self.db)
            .await?
            .map(|c| c.id))
    }

    /// Stores a new session. Accounts known from an earlier consent keep
    /// their link; ones the bank no longer shares lose their `uid`.
    pub async fn complete_bank_connection(
        &self,
        id: Uuid,
        session_id: &str,
        valid_until: DateTime<Utc>,
        accounts: Vec<NewBankAccount>,
    ) -> Result<()> {
        let db_tx = self.db.begin().await?;
        let updated = bank_connection::Entity::update_many()
            .col_expr(bank_connection::Column::AuthState, Expr::value(None::<String>))
            .col_expr(bank_connection::Column::SessionId, Expr::value(session_id))
            .col_expr(bank_connection::Column::ValidUntil, Expr::value(valid_until))
            .col_expr(bank_connection::Column::UpdatedAt, Expr::value(Utc::now()))
            .filter(bank_connection::Column::Id.eq(id))
            .exec(&db_tx)
            .await?;
        if updated.rows_affected == 0 {
            return Err(StoreError::Invalid("bank connection not found".into()));
        }
        bank_account::Entity::update_many()
            .col_expr(bank_account::Column::Uid, Expr::value(None::<String>))
            .filter(bank_account::Column::ConnectionId.eq(id))
            .exec(&db_tx)
            .await?;
        for new in accounts {
            let known = bank_account::Entity::find()
                .filter(bank_account::Column::ConnectionId.eq(id))
                .filter(bank_account::Column::IdentificationHash.eq(&new.identification_hash))
                .one(&db_tx)
                .await?;
            match known {
                Some(known) => {
                    let mut model: bank_account::ActiveModel = known.into();
                    model.uid = Set(new.uid);
                    model.name = Set(new.name);
                    model.iban_masked = Set(new.iban_masked);
                    model.is_card = Set(new.is_card);
                    model.next_sync_at = Set(None);
                    model.last_error = Set(None);
                    model.update(&db_tx).await?;
                }
                None => {
                    bank_account::ActiveModel {
                        id: Set(Uuid::now_v7()),
                        connection_id: Set(id),
                        identification_hash: Set(new.identification_hash),
                        uid: Set(new.uid),
                        name: Set(new.name),
                        iban_masked: Set(new.iban_masked),
                        is_card: Set(new.is_card),
                        currency: Set(new.currency),
                        account_id: Set(None),
                        last_synced_at: Set(None),
                        next_sync_at: Set(None),
                        last_error: Set(None),
                        start_date: Set(None),
                    }
                    .insert(&db_tx)
                    .await?;
                }
            }
        }
        db_tx.commit().await?;
        Ok(())
    }

    /// The bank ended this session. A newer session is left alone.
    pub async fn end_bank_session(&self, id: Uuid, session_id: &str) -> Result<()> {
        bank_connection::Entity::update_many()
            .col_expr(bank_connection::Column::SessionId, Expr::value(None::<String>))
            .col_expr(bank_connection::Column::UpdatedAt, Expr::value(Utc::now()))
            .filter(bank_connection::Column::Id.eq(id))
            .filter(bank_connection::Column::SessionId.eq(session_id))
            .exec(&self.db)
            .await?;
        Ok(())
    }

    /// Forgets a connection and its bank accounts. Transactions stay.
    pub async fn delete_bank_connection(&self, id: Uuid) -> Result<()> {
        bank_connection::Entity::delete_by_id(id).exec(&self.db).await?;
        Ok(())
    }

    /// Chooses which of our accounts a bank account feeds (`None` = none),
    /// and from which day on (`None` = everything the bank has).
    ///
    /// The next sync then fetches from that day again, unless only the date
    /// changed, to a later one: there is nothing new to fetch then, and what
    /// is stored stays.
    pub async fn link_bank_account(
        &self,
        id: Uuid,
        account_id: Option<Uuid>,
        start_date: Option<NaiveDate>,
    ) -> Result<()> {
        let start_date = start_date.filter(|_| account_id.is_some());
        let bank = bank_account::Entity::find_by_id(id)
            .one(&self.db)
            .await?
            .ok_or_else(|| StoreError::Invalid("bank account not found".into()))?;
        let same_account = bank.account_id == account_id;
        if same_account && bank.start_date == start_date {
            return Ok(());
        }
        if let Some(account_id) = account_id.filter(|_| !same_account) {
            let ours = account::Entity::find_by_id(account_id)
                .one(&self.db)
                .await?
                .ok_or_else(|| StoreError::Invalid("account not found".into()))?;
            if !ours.currency.eq_ignore_ascii_case(&bank.currency) {
                return Err(StoreError::Invalid(format!(
                    "'{}' is in {} but the bank account is in {}",
                    ours.name, ours.currency, bank.currency
                )));
            }
            let taken = bank_account::Entity::find()
                .filter(bank_account::Column::AccountId.eq(account_id))
                .one(&self.db)
                .await?;
            if taken.is_some() {
                return Err(StoreError::Conflict(format!("'{}' is already linked to another bank account", ours.name)));
            }
        }
        let goes_further_back = match (bank.start_date, start_date) {
            (Some(old), Some(new)) => new < old,
            (old, None) => old.is_some(),
            (None, Some(_)) => false,
        };
        let mut model: bank_account::ActiveModel = bank.into();
        model.account_id = Set(account_id);
        model.start_date = Set(start_date);
        if !same_account || goes_further_back {
            model.last_synced_at = Set(None);
            model.next_sync_at = Set(None);
            model.last_error = Set(None);
        }
        model.update(&self.db).await?;
        let what = match account_id {
            _ if same_account => "start date changed",
            Some(_) => "linked",
            None => "unlinked",
        };
        tracing::info!("bank account {what}");
        Ok(())
    }

    /// Reserves a bank account for syncing by moving its next sync to `next`.
    /// `false` if it isn't due: possibly another instance just took it.
    /// `force` ignores the schedule.
    pub async fn claim_bank_sync(&self, id: Uuid, next: DateTime<Utc>, force: bool) -> Result<bool> {
        let mut update = bank_account::Entity::update_many()
            .col_expr(bank_account::Column::NextSyncAt, Expr::value(next))
            .filter(bank_account::Column::Id.eq(id));
        if !force {
            update = update.filter(
                Condition::any()
                    .add(bank_account::Column::NextSyncAt.is_null())
                    .add(bank_account::Column::NextSyncAt.lte(Utc::now())),
            );
        }
        Ok(update.exec(&self.db).await?.rows_affected > 0)
    }

    /// `account_id` and `start_date` are what the sync ran for: if they
    /// changed meanwhile, the result says nothing about the new ones.
    pub async fn bank_sync_succeeded(
        &self,
        id: Uuid,
        account_id: Uuid,
        start_date: Option<NaiveDate>,
        at: DateTime<Utc>,
    ) -> Result<()> {
        let same_start = match start_date {
            Some(date) => bank_account::Column::StartDate.eq(date),
            None => bank_account::Column::StartDate.is_null(),
        };
        bank_account::Entity::update_many()
            .col_expr(bank_account::Column::LastSyncedAt, Expr::value(at))
            .col_expr(bank_account::Column::LastError, Expr::value(None::<String>))
            .filter(bank_account::Column::Id.eq(id))
            .filter(bank_account::Column::AccountId.eq(account_id))
            .filter(same_start)
            .exec(&self.db)
            .await?;
        Ok(())
    }

    pub async fn bank_sync_failed(&self, id: Uuid, error: &str, retry_at: DateTime<Utc>) -> Result<()> {
        bank_account::Entity::update_many()
            .col_expr(bank_account::Column::LastError, Expr::value(error))
            .col_expr(bank_account::Column::NextSyncAt, Expr::value(retry_at))
            .filter(bank_account::Column::Id.eq(id))
            .exec(&self.db)
            .await?;
        Ok(())
    }

    /// Stored transactions of an account in a date range, with their origin.
    pub async fn stored_transactions(
        &self,
        account_id: Uuid,
        from: NaiveDate,
        to: NaiveDate,
    ) -> Result<Vec<StoredTxn>> {
        let api_batches: std::collections::HashSet<Uuid> = import_batch::Entity::find()
            .filter(import_batch::Column::AccountId.eq(account_id))
            .all(&self.db)
            .await?
            .into_iter()
            .map(|b| Ok((b.id, parse_column::<ImportSource>(&b.source)?)))
            .collect::<Result<Vec<_>>>()?
            .into_iter()
            .filter_map(|(id, source)| (source == ImportSource::Api).then_some(id))
            .collect();
        Ok(txn::Entity::find()
            .filter(txn::Column::AccountId.eq(account_id))
            .filter(txn::Column::BookingDate.between(from, to))
            .all(&self.db)
            .await?
            .into_iter()
            .map(|t| StoredTxn {
                booking_date: t.booking_date,
                amount_minor: t.amount_minor,
                fingerprint: t.fingerprint,
                source: match t.import_batch_id {
                    Some(id) if api_batches.contains(&id) => ImportSource::Api,
                    _ => ImportSource::File,
                },
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use sea_orm::ConnectionTrait;
    use sea_orm_migration::MigratorTrait;

    use super::*;
    use crate::migration::Migrator;

    #[tokio::test]
    async fn upgrade_guesses_which_connected_accounts_are_cards() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pf.db").to_string_lossy().replace('\\', "/");
        let store = Store::connect(&format!("sqlite://{path}?mode=rwc")).await.unwrap();
        // Up to and including bank sync, the 5th migration.
        Migrator::up(&store.db, Some(5)).await.unwrap();
        let insert = "INSERT INTO bank_connection (id, bank_name, bank_country, valid_until, created_at, updated_at) \
             VALUES (x'01a29aa0e71a72789083750dd41adf6e', 'B', 'PT', '2027-01-01T00:00:00+00:00', \
             '2026-12-21T00:00:00+00:00', '2026-12-21T00:00:00+00:00'); \
             INSERT INTO bank_account (id, connection_id, identification_hash, name, iban_masked, currency) VALUES \
             (x'01a29aa0e71a72789083750dd41adf61', x'01a29aa0e71a72789083750dd41adf6e', 'a', 'A Conta', '…1234', 'EUR'), \
             (x'01a29aa0e71a72789083750dd41adf62', x'01a29aa0e71a72789083750dd41adf6e', 'b', 'B Titular', NULL, 'EUR')";
        store.db.execute_unprepared(insert).await.unwrap();
        store.migrate().await.unwrap();
        let accounts = store.list_bank_connections().await.unwrap().remove(0).accounts;
        assert_eq!(accounts.iter().map(|a| a.is_card).collect::<Vec<_>>(), [false, true]);
    }
}
