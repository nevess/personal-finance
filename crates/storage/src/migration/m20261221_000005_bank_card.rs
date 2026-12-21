//! Tells cards from accounts among what a bank shares.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[derive(DeriveIden)]
enum BankAccount {
    Table,
    IbanMasked,
    IsCard,
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(BankAccount::Table)
                    .add_column(ColumnDef::new(BankAccount::IsCard).boolean().not_null().default(false))
                    .to_owned(),
            )
            .await?;
        // Best guess for what is already connected: only cards come without
        // an IBAN. Renewing the consent stores the bank's own answer.
        let guess = Query::update()
            .table(BankAccount::Table)
            .value(BankAccount::IsCard, true)
            .and_where(Expr::col(BankAccount::IbanMasked).is_null())
            .to_owned();
        manager.execute(guess).await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.alter_table(Table::alter().table(BankAccount::Table).drop_column(BankAccount::IsCard).to_owned()).await
    }
}
