//! The date the user wants transactions from: for each linked bank account,
//! and for each file import. NULL = everything.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[derive(DeriveIden)]
enum BankAccount {
    Table,
    StartDate,
}

#[derive(DeriveIden)]
enum ImportBatch {
    Table,
    StartDate,
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(BankAccount::Table)
                    .add_column(ColumnDef::new(BankAccount::StartDate).date().null())
                    .to_owned(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(ImportBatch::Table)
                    .add_column(ColumnDef::new(ImportBatch::StartDate).date().null())
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(Table::alter().table(ImportBatch::Table).drop_column(ImportBatch::StartDate).to_owned())
            .await?;
        manager
            .alter_table(Table::alter().table(BankAccount::Table).drop_column(BankAccount::StartDate).to_owned())
            .await
    }
}
