use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                "CREATE TABLE api_apps (
                     id VARCHAR PRIMARY KEY,
                     name VARCHAR NOT NULL,
                     redirect_uris JSONB NOT NULL,
                     created_at TIMESTAMPTZ NOT NULL
                 );
                 CREATE TABLE api_tokens (
                     id BIGSERIAL PRIMARY KEY,
                     token_hash VARCHAR NOT NULL UNIQUE,
                     name VARCHAR NOT NULL,
                     user_id BIGINT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
                     app_id VARCHAR REFERENCES api_apps (id) ON DELETE CASCADE,
                     scopes VARCHAR NOT NULL,
                     created_at TIMESTAMPTZ NOT NULL,
                     expires_at TIMESTAMPTZ,
                     last_used_at TIMESTAMPTZ
                 );
                 CREATE TABLE api_codes (
                     code_hash VARCHAR PRIMARY KEY,
                     app_id VARCHAR NOT NULL REFERENCES api_apps (id) ON DELETE CASCADE,
                     user_id BIGINT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
                     redirect_uri VARCHAR NOT NULL,
                     scopes VARCHAR NOT NULL,
                     code_challenge VARCHAR NOT NULL,
                     expires_at TIMESTAMPTZ NOT NULL
                 );",
            )
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared("DROP TABLE api_codes; DROP TABLE api_tokens; DROP TABLE api_apps;")
            .await?;
        Ok(())
    }
}
