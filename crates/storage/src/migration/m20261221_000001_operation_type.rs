//! Keeps the bank's own operation code (TPA, SDD, CRÉDITOS, ...): a strong
//! hint for categorisation.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[derive(DeriveIden)]
enum Txn {
    Table,
    OperationType,
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(Txn::Table)
                    .add_column(ColumnDef::new(Txn::OperationType).string().null())
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.alter_table(Table::alter().table(Txn::Table).drop_column(Txn::OperationType).to_owned()).await
    }
}
