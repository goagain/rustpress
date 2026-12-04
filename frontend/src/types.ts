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

export type FieldValues = Record<string, unknown>;

export interface Post {
  id: string;
  title: string;
  content: string;
  category: string | null;
  author_id: number;
  created_at: string;
  updated_at: string;
}

export interface PostResponse {
  id: string;
  title: string;
  content: string;
  category: string | null;
  description: string | null;
  author_id: number;
  created_at: string;
  updated_at: string;
  content_type: string;
  fields: FieldValues;
}

export interface PageData {
  posts: Post[];
  current_post: Post | null;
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

/** An account on another site that the user can sign in with */
export interface Identity {
  provider: string;
  label: string;
  /** False if the plugin was disabled or removed */
  available: boolean;
  email: string | null;
  /** Null if no account is connected */
  connected_at: string | null;
}

export interface User {
  id: number;
  username: string;
  email: string;
  role: 'Root' | 'Admin' | 'User';
  created_at: string;
  updated_at: string;
}

export interface CreatePostRequest {
  title: string;
  category: string | null;
  description: string | null;
  content: string;
  content_type: string;
  fields: FieldValues;
}

export interface PostVersionResponse {
  id: string;
  post_id: string;
  title: string;
  content: string;
  category: string;
  version_number: number;
  created_at: string;
  created_by: number;
  change_note: string | null;
}

export interface PostDraftResponse {
  id: string;
  post_id: string | null;
  title: string;
  content: string;
  category: string;
  author_id: number;
  created_at: string;
  updated_at: string;
  description: string | null;
  content_type: string;
  fields: FieldValues;
}

export interface SaveDraftRequest {
  post_id?: number | null;
  title: string;
  content: string;
  category: string;
  description?: string | null;
  content_type: string;
  fields: FieldValues;
}

export interface UpdatePostRequest {
  title?: string;
  content?: string;
  category?: string;
  description?: string;
  create_version?: boolean;
  change_note?: string;
  fields?: FieldValues;
}

declare global {
  interface Window {
    __INITIAL_DATA__?: PageData;
  }
}

