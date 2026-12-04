use sea_orm::entity::prelude::*;

/// Accounts on other sites that users sign in with
#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq)]
#[sea_orm(table_name = "user_identities")]
pub struct Model {
    /// ID of the plugin
    #[sea_orm(primary_key, auto_increment = false)]
    pub provider: String,
    /// ID of the account on the other site
    #[sea_orm(primary_key, auto_increment = false)]
    pub subject: String,
    pub user_id: i64,
    /// Only to show which account it is
    pub email: String,
    pub created_at: DateTimeWithTimeZone,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
