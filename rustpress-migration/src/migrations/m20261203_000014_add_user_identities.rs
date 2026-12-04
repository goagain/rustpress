use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                "CREATE TABLE user_identities (
                     provider VARCHAR NOT NULL,
                     subject VARCHAR NOT NULL,
                     user_id BIGINT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
                     email VARCHAR NOT NULL,
                     created_at TIMESTAMPTZ NOT NULL,
                     PRIMARY KEY (provider, subject),
                     UNIQUE (user_id, provider)
                 );",
            )
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared("DROP TABLE user_identities;")
            .await?;
        Ok(())
    }
}
