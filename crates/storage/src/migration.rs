//! Schema migrations, shared by SQLite and PostgreSQL. Add new migrations to
//! the end of [`Migrator::migrations`]; never edit one that has shipped.

mod m20261220_000001_initial;
mod m20261221_000001_operation_type;
mod m20261221_000002_categorisation;
mod m20261221_000003_budgets;
mod m20261221_000004_bank_sync;
mod m20261221_000005_bank_card;
mod m20261222_000001_start_date;

use sea_orm_migration::prelude::*;

pub struct Migrator;

#[async_trait::async_trait]
impl MigratorTrait for Migrator {
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        vec![
            Box::new(m20261220_000001_initial::Migration),
            Box::new(m20261221_000001_operation_type::Migration),
            Box::new(m20261221_000002_categorisation::Migration),
            Box::new(m20261221_000003_budgets::Migration),
            Box::new(m20261221_000004_bank_sync::Migration),
            Box::new(m20261221_000005_bank_card::Migration),
            Box::new(m20261222_000001_start_date::Migration),
        ]
    }
}
