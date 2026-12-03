use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                "CREATE TABLE media_files (
                     name VARCHAR PRIMARY KEY,
                     url VARCHAR NOT NULL,
                     plugin_id VARCHAR NOT NULL,
                     content_type VARCHAR NOT NULL,
                     size BIGINT NOT NULL,
                     user_id BIGINT,
                     uploaded BOOLEAN NOT NULL,
                     created_at TIMESTAMPTZ NOT NULL
                 );",
            )
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared("DROP TABLE media_files;")
            .await?;
        Ok(())
    }
}
