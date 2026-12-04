// Admin frontend types

export interface User {
  id: number;
  username: string;
  email: string;
  role: 'Root' | 'Admin' | 'User';
  created_at: string;
  updated_at: string;
}

export type FieldType =
  | 'text'
  | 'textarea'
  | 'url'
  | 'image'
  | 'number'
  | 'boolean'
  | 'date'
  | 'select'
  | 'list';

export interface ContentField {
  name: string;
  label: string;
  type: FieldType;
  required: boolean;
  description?: string;
  options: string[];
}

export interface ContentType {
  id: string;
  label: string;
  plural_label: string;
  slug: string;
  fields: ContentField[];
  /** Plugin that defines the type */
  plugin?: string;
}

export interface PostResponse {
  id: string;
  title: string;
  content: string;
  category: string;
  author_id: number;
  created_at: string;
  updated_at: string;
  content_type: string;
}

export interface LoginRequest {
  username: string;
  password: string;
}

export interface LoginResponse {
  access_token: string;
  refresh_token: string;
  token_type: string;
  expires_in: number;
}

export interface LoginProvider {
  id: string;
  /** Name of the other site, such as "Google" */
  label: string;
}

// Admin types
export interface SettingItem {
  key: string;
  value: any;
  label: string;
  description?: string;
  input_type: string;
  options?: string[];
}

export interface SettingsTab {
  id: string;
  label: string;
  description?: string;
  items: SettingItem[];
}

export interface AdminSettingsTabsResponse {
  tabs: SettingsTab[];
}

export interface AdminSettingsUpdateRequest {
  settings: Record<string, any>;
}

export interface AdminUserListResponse {
  user: User;
  is_banned: boolean;
}

export interface AdminPostListResponse {
  post: PostResponse;
}

export interface AdminBanUserRequest {
  banned: boolean;
}

export interface AdminResetPasswordRequest {
  new_password: string;
}

export interface AdminResetPasswordResponse {
  success: boolean;
  message: string;
}

export interface AdminPluginListResponse {
  id: number;
  plugin_id: string;
  name: string;
  description: string | null;
  version: string;
  enabled: boolean;
  status: string; // "enabled", "disabled", "pending_review"
  manifest: any;
  created_at: string;
  updated_at: string;
  requires_permission_review?: boolean;
  new_permissions?: string[];
}

/** The readable name of a plugin, if it has one */
export const pluginTitle = (plugin: AdminPluginListResponse): string =>
  plugin.manifest?.package?.title || plugin.name;

export interface PluginSetting {
  name: string;
  label: string;
  type: 'text' | 'url' | 'secret' | 'select' | 'checkbox';
  description: string;
  required: boolean;
  default: string;
  options: string[];
  /** Always null for secrets */
  value: string | null;
  is_set: boolean;
}

export interface MediaFile {
  name: string;
  url: string;
  is_image: boolean;
  size: number;
  created_at: string;
  /** Whether a plugin stores the file */
  external: boolean;
  /** Entries have an ID, site settings and drafts of new entries do not */
  used_in: { title: string; post_id: number | null }[];
}

export interface MediaFilePage {
  files: MediaFile[];
  /** Number of files on all pages */
  total: number;
}

export interface MediaOverview {
  /** The plugin that stores new files, if one is enabled */
  store: { plugin_id: string; missing: string[] } | null;
  /** Files that are only on this server */
  local: { count: number; bytes: number };
  external: number;
}

export interface MediaFailure {
  name: string;
  reason: string;
}

export interface MediaBatch {
  done: number;
  failed: MediaFailure[];
  next: string | null;
}

export interface AdminPluginUpdateRequest {
  enabled?: boolean;
  config?: any;
}

export interface PluginPermissionInfo {
  permission: string;
  is_granted: boolean;
  permission_type: 'required' | 'optional';
  description?: string;
}

export interface PluginPermissionsResponse {
  plugin_id: string;
  permissions: PluginPermissionInfo[];
}

export interface UpdatePluginPermissionsRequest {
  permissions: Record<string, boolean>;
}

export interface PluginInstallRequest {
  rpk_data: string;
  permission_grants: Record<string, boolean>;
}

export interface AdminPluginEnableResponse {
  plugin: AdminPluginListResponse;
  new_permissions: string[];
  requires_permission_review: boolean;
}

export interface AdminOpenAITestResponse {
  success: boolean;
  message: string;
}

// OpenAI types
export interface OpenAIApiKeyResponse {
  id: number;
  name: string;
  api_key_masked: string;
  endpoint: string | null;
  is_default: boolean;
  default_model: string | null;
  created_at: string;
  updated_at: string;
}

export interface CreateOpenAIApiKeyRequest {
  name: string;
  api_key: string;
  endpoint?: string;
  is_default?: boolean;
  default_model?: string;
}

export interface UpdateOpenAIApiKeyRequest {
  name?: string;
  api_key?: string;
  endpoint?: string;
  is_default?: boolean;
  default_model?: string;
}

export interface TestOpenAIApiKeyResponse {
  success: boolean;
  message: string;
  response_content?: string;
  model_used?: string;
  token_usage?: TestTokenUsage;
}

export interface TestTokenUsage {
  prompt_tokens: number;
  completion_tokens: number;
  total_tokens: number;
}

export interface OpenAIModel {
  id: string;
  object: string;
  created: number;
  owned_by: string;
}

export interface ListOpenAIModelsResponse {
  models: OpenAIModel[];
  default_model: string | null;
}

export interface SetDefaultModelRequest {
  model_id: string;
}

export type InstallOutcome = 'installed' | 'updated' | 'needs_review';

export interface MarketplaceListing {
  kind: 'plugin' | 'theme';
  id: string;
  name: string;
  description: string;
  author: string;
  homepage: string;
  version: string;
  size: number;
  permissions: string[];
  optional_permissions: string[];
  installed: string | null;
  action: 'install' | 'update' | null;
  problem: string | null;
}

export interface ThemeInfo {
  id: string;
  name: string;
  version: string;
  description: string;
  author: string;
  active: boolean;
  removable: boolean;
}

export interface ApiScope {
  id: string;
  description: string;
}

export interface ApiApp {
  id: string;
  name: string;
  redirect_uris: string[];
}

export interface ApiTokenInfo {
  id: number;
  name: string;
  username: string;
  app_id: string | null;
  scopes: string[];
  created_at: string;
  expires_at: string | null;
  last_used_at: string | null;
}

export interface AccessOverview {
  scopes: ApiScope[];
  apps: ApiApp[];
  tokens: ApiTokenInfo[];
}

export interface AuthorizationInfo {
  app: string;
  publisher: string | null;
  local: boolean;
  destination: string;
  scopes: ApiScope[];
  username: string;
  valid_days: number;
}
