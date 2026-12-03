use sea_orm::entity::prelude::*;

/// Uploaded files that a plugin stores outside this server
#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq)]
#[sea_orm(table_name = "media_files")]
pub struct Model {
    /// The file is published as `/uploads/<name>`
    #[sea_orm(primary_key, auto_increment = false)]
    pub name: String,
    pub url: String,
    pub plugin_id: String,
    pub content_type: String,
    pub size: i64,
    /// Who started the upload. Empty for files that the server moved
    pub user_id: Option<i64>,
    /// False until the file was found at its address
    pub uploaded: bool,
    pub created_at: DateTimeWithTimeZone,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
