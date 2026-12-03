use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

/// Editable starting point for portfolio sites
const PROJECT: &str = r#"{
    "id": "project",
    "label": "Project",
    "plural_label": "Projects",
    "slug": "projects",
    "fields": [
        { "name": "website", "label": "Website", "type": "url" },
        { "name": "repository", "label": "Source code", "type": "url" },
        { "name": "technologies", "label": "Technologies", "type": "list" },
        { "name": "cover", "label": "Cover image", "type": "image" }
    ]
}"#;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        db.execute_unprepared(
            "CREATE TABLE content_types (id VARCHAR PRIMARY KEY, definition JSONB NOT NULL);
             ALTER TABLE posts
                 ADD COLUMN content_type VARCHAR NOT NULL DEFAULT 'post',
                 ADD COLUMN fields JSONB NOT NULL DEFAULT '{}';
             ALTER TABLE post_drafts
                 ADD COLUMN content_type VARCHAR NOT NULL DEFAULT 'post',
                 ADD COLUMN fields JSONB NOT NULL DEFAULT '{}';
             ALTER TABLE post_versions
                 ADD COLUMN description TEXT,
                 ADD COLUMN fields JSONB NOT NULL DEFAULT '{}';
             CREATE INDEX idx_posts_content_type ON posts (content_type);",
        )
        .await?;
        db.execute_unprepared(&format!(
            "INSERT INTO content_types (id, definition) VALUES ('project', '{PROJECT}')"
        ))
        .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(
                "DROP INDEX idx_posts_content_type;
                 ALTER TABLE post_versions DROP COLUMN description, DROP COLUMN fields;
                 ALTER TABLE post_drafts DROP COLUMN content_type, DROP COLUMN fields;
                 ALTER TABLE posts DROP COLUMN content_type, DROP COLUMN fields;
                 DROP TABLE content_types;",
            )
            .await?;
        Ok(())
    }
}
