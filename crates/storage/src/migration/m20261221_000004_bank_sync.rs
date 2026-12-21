//! Automatic bank sync. A `bank_connection` is one consent at one bank; its
//! `bank_account` rows are the accounts the bank shared, each optionally
//! linked to an account of ours.

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[derive(DeriveIden)]
enum BankConnection {
    Table,
    Id,
    BankName,
    BankCountry,
    AuthState,
    SessionId,
    ValidUntil,
    CreatedAt,
    UpdatedAt,
}

#[derive(DeriveIden)]
enum BankAccount {
    Table,
    Id,
    ConnectionId,
    IdentificationHash,
    Uid,
    Name,
    IbanMasked,
    Currency,
    AccountId,
    LastSyncedAt,
    NextSyncAt,
    LastError,
}

#[derive(DeriveIden)]
enum Account {
    Table,
    Id,
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(BankConnection::Table)
                    .col(ColumnDef::new(BankConnection::Id).uuid().not_null().primary_key())
                    .col(ColumnDef::new(BankConnection::BankName).string().not_null())
                    .col(ColumnDef::new(BankConnection::BankCountry).string().not_null())
                    .col(ColumnDef::new(BankConnection::AuthState).string().null().unique_key())
                    .col(ColumnDef::new(BankConnection::SessionId).string().null())
                    .col(ColumnDef::new(BankConnection::ValidUntil).timestamp_with_time_zone().null())
                    .col(ColumnDef::new(BankConnection::CreatedAt).timestamp_with_time_zone().not_null())
                    .col(ColumnDef::new(BankConnection::UpdatedAt).timestamp_with_time_zone().not_null())
                    .to_owned(),
            )
            .await?;
        manager
            .create_table(
                Table::create()
                    .table(BankAccount::Table)
                    .col(ColumnDef::new(BankAccount::Id).uuid().not_null().primary_key())
                    .col(ColumnDef::new(BankAccount::ConnectionId).uuid().not_null())
                    .col(ColumnDef::new(BankAccount::IdentificationHash).string().not_null())
                    .col(ColumnDef::new(BankAccount::Uid).string().null())
                    .col(ColumnDef::new(BankAccount::Name).string().not_null())
                    .col(ColumnDef::new(BankAccount::IbanMasked).string().null())
                    .col(ColumnDef::new(BankAccount::Currency).string().not_null())
                    // Unique: one of our accounts is fed by at most one bank account.
                    .col(ColumnDef::new(BankAccount::AccountId).uuid().null().unique_key())
                    .col(ColumnDef::new(BankAccount::LastSyncedAt).timestamp_with_time_zone().null())
                    .col(ColumnDef::new(BankAccount::NextSyncAt).timestamp_with_time_zone().null())
                    .col(ColumnDef::new(BankAccount::LastError).text().null())
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_bank_account_connection")
                            .from(BankAccount::Table, BankAccount::ConnectionId)
                            .to(BankConnection::Table, BankConnection::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_bank_account_account")
                            .from(BankAccount::Table, BankAccount::AccountId)
                            .to(Account::Table, Account::Id),
                    )
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .name("ux_bank_account_connection_hash")
                    .table(BankAccount::Table)
                    .col(BankAccount::ConnectionId)
                    .col(BankAccount::IdentificationHash)
                    .unique()
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.drop_table(Table::drop().table(BankAccount::Table).to_owned()).await?;
        manager.drop_table(Table::drop().table(BankConnection::Table).to_owned()).await
    }
}
