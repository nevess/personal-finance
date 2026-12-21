//! Monthly budgets per category. Each row sets the amount from `valid_from`
//! (first day of a month) until the next row for the same category, so
//! changing a budget never rewrites the past. An amount of 0 means "no
//! budget from this month".

use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[derive(DeriveIden)]
enum Budget {
    Table,
    Id,
    CategoryId,
    AmountMinor,
    ValidFrom,
    Version,
    CreatedAt,
    UpdatedAt,
}

#[derive(DeriveIden)]
enum Category {
    Table,
    Id,
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .create_table(
                Table::create()
                    .table(Budget::Table)
                    .col(ColumnDef::new(Budget::Id).uuid().not_null().primary_key())
                    .col(ColumnDef::new(Budget::CategoryId).uuid().not_null())
                    .col(ColumnDef::new(Budget::AmountMinor).big_integer().not_null())
                    .col(ColumnDef::new(Budget::ValidFrom).date().not_null())
                    .col(ColumnDef::new(Budget::Version).integer().not_null().default(1))
                    .col(ColumnDef::new(Budget::CreatedAt).timestamp_with_time_zone().not_null())
                    .col(ColumnDef::new(Budget::UpdatedAt).timestamp_with_time_zone().not_null())
                    .foreign_key(
                        ForeignKey::create()
                            .name("fk_budget_category")
                            .from(Budget::Table, Budget::CategoryId)
                            .to(Category::Table, Category::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .to_owned(),
            )
            .await?;
        manager
            .create_index(
                Index::create()
                    .name("ux_budget_category_from")
                    .table(Budget::Table)
                    .col(Budget::CategoryId)
                    .col(Budget::ValidFrom)
                    .unique()
                    .to_owned(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.drop_table(Table::drop().table(Budget::Table).to_owned()).await
    }
}
