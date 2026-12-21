//! Rules, merchant memory, and the columns that explain how a transaction got
//! its category.

#![allow(clippy::enum_variant_names)]

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[derive(DeriveIden)]
enum Rule {
    Table,
    Id,
    Priority,
    Name,
    Enabled,
    Builtin,
    MatchField,
    MatchOp,
    Pattern,
    Direction,
    AmountMin,
    AmountMax,
    AccountId,
    CategoryId,
    CreatedFromTxnId,
    Version,
    CreatedAt,
    UpdatedAt,
}

#[derive(DeriveIden)]
enum MerchantMemory {
    Table,
    Merchant,
    CategoryId,
    Hits,
    UpdatedAt,
}

#[derive(DeriveIden)]
enum Txn {
    Table,
    RuleId,
    TransferGroupId,
}

#[derive(DeriveIden)]
enum Category {
    Table,
    Id,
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
                    .table(Rule::Table)
                    .col(ColumnDef::new(Rule::Id).uuid().not_null().primary_key())
                    .col(ColumnDef::new(Rule::Priority).integer().not_null().default(100))
                    .col(ColumnDef::new(Rule::Name).string().null())
                    .col(ColumnDef::new(Rule::Enabled).boolean().not_null().default(true))
                    .col(ColumnDef::new(Rule::Builtin).boolean().not_null().default(false))
                    .col(ColumnDef::new(Rule::MatchField).string().not_null())
                    .col(ColumnDef::new(Rule::MatchOp).string().not_null())
                    .col(ColumnDef::new(Rule::Pattern).string().not_null())
                    .col(ColumnDef::new(Rule::Direction).string().not_null().default("any"))
                    .col(ColumnDef::new(Rule::AmountMin).big_integer().null())
                    .col(ColumnDef::new(Rule::AmountMax).big_integer().null())
                    .col(ColumnDef::new(Rule::AccountId).uuid().null())
                    .col(ColumnDef::new(Rule::CategoryId).uuid().not_null())
                    .col(ColumnDef::new(Rule::CreatedFromTxnId).uuid().null())
                    .col(ColumnDef::new(Rule::Version).integer().not_null().default(1))
                    .col(ColumnDef::new(Rule::CreatedAt).timestamp_with_time_zone().not_null())
                    .col(ColumnDef::new(Rule::UpdatedAt).timestamp_with_time_zone().not_null())
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_rule_category")
                            .from(Rule::Table, Rule::CategoryId)
                            .to(Category::Table, Category::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_rule_account")
                            .from(Rule::Table, Rule::AccountId)
                            .to(Account::Table, Account::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;

        manager
            .create_table(
                Table::create()
                    .table(MerchantMemory::Table)
                    .col(ColumnDef::new(MerchantMemory::Merchant).string().not_null().primary_key())
                    .col(ColumnDef::new(MerchantMemory::CategoryId).uuid().not_null())
                    .col(ColumnDef::new(MerchantMemory::Hits).integer().not_null().default(1))
                    .col(ColumnDef::new(MerchantMemory::UpdatedAt).timestamp_with_time_zone().not_null())
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_merchant_memory_category")
                            .from(MerchantMemory::Table, MerchantMemory::CategoryId)
                            .to(Category::Table, Category::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;

        // SQLite allows one column per ALTER TABLE.
        for column in [Txn::RuleId, Txn::TransferGroupId] {
            manager
                .alter_table(
                    Table::alter().table(Txn::Table).add_column(ColumnDef::new(column).uuid().null()).to_owned(),
                )
                .await?;
        }
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        for column in [Txn::RuleId, Txn::TransferGroupId] {
            manager.alter_table(Table::alter().table(Txn::Table).drop_column(column).to_owned()).await?;
        }
        manager.drop_table(Table::drop().table(MerchantMemory::Table).to_owned()).await?;
        manager.drop_table(Table::drop().table(Rule::Table).to_owned()).await
    }
}
