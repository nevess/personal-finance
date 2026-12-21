// Iden variants must match the column names, e.g. Account::AccountType.
#![allow(clippy::enum_variant_names)]

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[derive(DeriveIden)]
enum Institution {
    Table,
    Id,
    Name,
    Bic,
    CreatedAt,
}

#[derive(DeriveIden)]
enum Account {
    Table,
    Id,
    InstitutionId,
    Name,
    AccountType,
    Currency,
    IbanMasked,
    Archived,
    Version,
    CreatedAt,
    UpdatedAt,
}

#[derive(DeriveIden)]
enum Category {
    Table,
    Id,
    ParentId,
    Name,
    Kind,
    IrsCategory,
    Sort,
    Archived,
    Version,
    CreatedAt,
    UpdatedAt,
}

#[derive(DeriveIden)]
enum ImportBatch {
    Table,
    Id,
    AccountId,
    Source,
    FileName,
    FileHash,
    InstanceId,
    RowCount,
    InsertedCount,
    ImportedAt,
}

#[derive(DeriveIden)]
enum Txn {
    Table,
    Id,
    AccountId,
    ImportBatchId,
    BookingDate,
    ValueDate,
    AmountMinor,
    Currency,
    DescriptionRaw,
    DescriptionNorm,
    Merchant,
    CounterpartyIban,
    BalanceAfterMinor,
    Fingerprint,
    CategoryId,
    CategorySource,
    Note,
    Version,
    CreatedAt,
    UpdatedAt,
}

fn id<T: IntoIden>(col: T) -> ColumnDef {
    ColumnDef::new(col).uuid().not_null().primary_key().to_owned()
}
fn uuid<T: IntoIden>(col: T) -> ColumnDef {
    ColumnDef::new(col).uuid().not_null().to_owned()
}
fn uuid_null<T: IntoIden>(col: T) -> ColumnDef {
    ColumnDef::new(col).uuid().null().to_owned()
}
fn text<T: IntoIden>(col: T) -> ColumnDef {
    ColumnDef::new(col).string().not_null().to_owned()
}
fn text_null<T: IntoIden>(col: T) -> ColumnDef {
    ColumnDef::new(col).string().null().to_owned()
}
fn timestamp<T: IntoIden>(col: T) -> ColumnDef {
    ColumnDef::new(col).timestamp_with_time_zone().not_null().to_owned()
}
fn int_default<T: IntoIden>(col: T, value: i32) -> ColumnDef {
    ColumnDef::new(col).integer().not_null().default(value).to_owned()
}
fn flag<T: IntoIden>(col: T) -> ColumnDef {
    ColumnDef::new(col).boolean().not_null().default(false).to_owned()
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(Institution::Table)
                    .col(id(Institution::Id))
                    .col(text(Institution::Name).unique_key().to_owned())
                    .col(text_null(Institution::Bic))
                    .col(timestamp(Institution::CreatedAt))
                    .to_owned(),
            )
            .await?;

        manager
            .create_table(
                Table::create()
                    .table(Account::Table)
                    .col(id(Account::Id))
                    .col(uuid(Account::InstitutionId))
                    .col(text(Account::Name).unique_key().to_owned())
                    .col(text(Account::AccountType))
                    .col(ColumnDef::new(Account::Currency).string_len(3).not_null())
                    .col(text_null(Account::IbanMasked))
                    .col(flag(Account::Archived))
                    .col(int_default(Account::Version, 1))
                    .col(timestamp(Account::CreatedAt))
                    .col(timestamp(Account::UpdatedAt))
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_account_institution")
                            .from(Account::Table, Account::InstitutionId)
                            .to(Institution::Table, Institution::Id),
                    )
                    .to_owned(),
            )
            .await?;

        manager
            .create_table(
                Table::create()
                    .table(Category::Table)
                    .col(id(Category::Id))
                    .col(uuid_null(Category::ParentId))
                    .col(text(Category::Name))
                    .col(text(Category::Kind))
                    .col(text_null(Category::IrsCategory))
                    .col(int_default(Category::Sort, 0))
                    .col(flag(Category::Archived))
                    .col(int_default(Category::Version, 1))
                    .col(timestamp(Category::CreatedAt))
                    .col(timestamp(Category::UpdatedAt))
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_category_parent")
                            .from(Category::Table, Category::ParentId)
                            .to(Category::Table, Category::Id),
                    )
                    .to_owned(),
            )
            .await?;

        manager
            .create_table(
                Table::create()
                    .table(ImportBatch::Table)
                    .col(id(ImportBatch::Id))
                    .col(uuid(ImportBatch::AccountId))
                    .col(text(ImportBatch::Source))
                    .col(text_null(ImportBatch::FileName))
                    .col(text_null(ImportBatch::FileHash))
                    .col(uuid(ImportBatch::InstanceId))
                    .col(int_default(ImportBatch::RowCount, 0))
                    .col(int_default(ImportBatch::InsertedCount, 0))
                    .col(timestamp(ImportBatch::ImportedAt))
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_import_batch_account")
                            .from(ImportBatch::Table, ImportBatch::AccountId)
                            .to(Account::Table, Account::Id),
                    )
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .name("ix_import_batch_account_hash")
                    .table(ImportBatch::Table)
                    .col(ImportBatch::AccountId)
                    .col(ImportBatch::FileHash)
                    .to_owned(),
            )
            .await?;

        manager
            .create_table(
                Table::create()
                    .table(Txn::Table)
                    .col(id(Txn::Id))
                    .col(uuid(Txn::AccountId))
                    .col(uuid_null(Txn::ImportBatchId))
                    .col(ColumnDef::new(Txn::BookingDate).date().not_null())
                    .col(ColumnDef::new(Txn::ValueDate).date().null())
                    .col(ColumnDef::new(Txn::AmountMinor).big_integer().not_null())
                    .col(ColumnDef::new(Txn::Currency).string_len(3).not_null())
                    .col(ColumnDef::new(Txn::DescriptionRaw).text().not_null())
                    .col(ColumnDef::new(Txn::DescriptionNorm).text().null())
                    .col(text_null(Txn::Merchant))
                    .col(text_null(Txn::CounterpartyIban))
                    .col(ColumnDef::new(Txn::BalanceAfterMinor).big_integer().null())
                    .col(text(Txn::Fingerprint).unique_key().to_owned())
                    .col(uuid_null(Txn::CategoryId))
                    .col(ColumnDef::new(Txn::CategorySource).string().not_null().default("none"))
                    .col(ColumnDef::new(Txn::Note).text().null())
                    .col(int_default(Txn::Version, 1))
                    .col(timestamp(Txn::CreatedAt))
                    .col(timestamp(Txn::UpdatedAt))
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_txn_account")
                            .from(Txn::Table, Txn::AccountId)
                            .to(Account::Table, Account::Id),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_txn_import_batch")
                            .from(Txn::Table, Txn::ImportBatchId)
                            .to(ImportBatch::Table, ImportBatch::Id),
                    )
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_txn_category")
                            .from(Txn::Table, Txn::CategoryId)
                            .to(Category::Table, Category::Id),
                    )
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .name("ix_txn_account_date")
                    .table(Txn::Table)
                    .col(Txn::AccountId)
                    .col(Txn::BookingDate)
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(Index::create().name("ix_txn_category").table(Txn::Table).col(Txn::CategoryId).to_owned())
            .await?;

        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        for table in [
            Txn::Table.into_iden(),
            ImportBatch::Table.into_iden(),
            Category::Table.into_iden(),
            Account::Table.into_iden(),
            Institution::Table.into_iden(),
        ] {
            manager.drop_table(Table::drop().table(table).to_owned()).await?;
        }
        Ok(())
    }
}
