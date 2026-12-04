import type {
  LoginRequest,
  LoginResponse,
  LoginProvider,
  AdminSettingsTabsResponse,
  AdminSettingsUpdateRequest,
  AdminUserListResponse,
  AdminPostListResponse,
  AdminResetPasswordResponse,
  AdminPluginListResponse,
  AdminPluginUpdateRequest,
  AdminPluginEnableResponse,
  PluginPermissionsResponse,
  UpdatePluginPermissionsRequest,
  ContentType,
  InstallOutcome,
  MarketplaceListing,
  MediaBatch,
  MediaFilePage,
  MediaOverview,
  PluginSetting,
  ThemeInfo,
  AccessOverview,
  AuthorizationInfo,
  OpenAIApiKeyResponse,
  CreateOpenAIApiKeyRequest,
  UpdateOpenAIApiKeyRequest,
  TestOpenAIApiKeyResponse,
  ListOpenAIModelsResponse,
  SetDefaultModelRequest,
} from '../types';

const API_BASE_URL = '/api';

// Get stored token
const getAccessToken = (): string | null => {
  return localStorage.getItem('access_token');
};

const getRefreshToken = (): string | null => {
  return localStorage.getItem('refresh_token');
};

// Save tokens
export const saveTokens = (tokens: LoginResponse): void => {
  localStorage.setItem('access_token', tokens.access_token);
  localStorage.setItem('refresh_token', tokens.refresh_token);
};

// Clear tokens
export const clearTokens = (): void => {
  localStorage.removeItem('access_token');
  localStorage.removeItem('refresh_token');
};

// Check if authenticated
export const isAuthenticated = (): boolean => {
  return getAccessToken() !== null;
};

// Refresh token
const refreshAccessToken = async (): Promise<string | null> => {
  const refreshToken = getRefreshToken();
  if (!refreshToken) {
    return null;
  }

  try {
    const response = await fetch(`${API_BASE_URL}/auth/refresh`, {
      method: 'POST',
      headers: {
        'Content-Type': 'application/json',
      },
      body: JSON.stringify({ refresh_token: refreshToken }),
    });

    if (response.ok) {
      const data = await response.json();
      localStorage.setItem('access_token', data.access_token);
      return data.access_token;
    }
  } catch (error) {
    console.error('Failed to refresh token:', error);
  }

  return null;
};

// Authenticated fetch
const authenticatedFetch = async (
  url: string,
  options: RequestInit = {}
): Promise<Response> => {
  const token = getAccessToken();

  const headers: HeadersInit = {
    'Content-Type': 'application/json',
    ...(token && { Authorization: `Bearer ${token}` }),
    ...options.headers,
  };

  let response = await fetch(url, { ...options, headers });

  // If token expired, try to refresh
  if (response.status === 401 && token) {
    const newToken = await refreshAccessToken();
    if (newToken) {
      const newHeaders: HeadersInit = {
        ...headers,
        Authorization: `Bearer ${newToken}`,
      };
      response = await fetch(url, { ...options, headers: newHeaders });
    } else {
      // The app notices this and asks for the login, without leaving the page
      clearTokens();
    }
  }

  return response;
};

// Message from an error response, if it has one
const errorMessage = async (response: Response, fallback: string): Promise<string> => {
  const data = await response.json().catch(() => null);
  return data?.message || fallback;
};

// Address that signs in on another site and then comes back to this page
export const externalLoginUrl = (provider: string): string => {
  const page = window.location.pathname + window.location.search;
  return `${API_BASE_URL}/auth/external/${encodeURIComponent(provider)}/start?return_to=${encodeURIComponent(page)}`;
};

// Whether the browser just came back from another site
export const hasLoginResult = (): boolean => window.location.hash === '#login-result';

// API methods
export const api = {
  // Authentication related
  async login(credentials: LoginRequest): Promise<LoginResponse> {
    const response = await fetch(`${API_BASE_URL}/auth/login`, {
      method: 'POST',
      headers: {
        'Content-Type': 'application/json',
      },
      body: JSON.stringify(credentials),
    });

    if (!response.ok) {
      throw new Error('Login failed');
    }

    return response.json();
  },

  async getLoginProviders(): Promise<LoginProvider[]> {
    const response = await fetch(`${API_BASE_URL}/auth/providers`);
    if (!response.ok) {
      throw new Error('Failed to load the ways to sign in');
    }
    return response.json();
  },

  /** Returns nothing if an account was connected instead. Works only once. */
  async takeLoginResult(): Promise<LoginResponse | null> {
    history.replaceState(history.state, '', window.location.pathname + window.location.search);
    const response = await fetch(`${API_BASE_URL}/auth/external/result`, { method: 'POST' });
    if (!response.ok) {
      const data = await response.json().catch(() => null);
      throw new Error(data?.message || 'Could not sign in');
    }
    return response.status === 204 ? null : response.json();
  },

  async getCurrentUser() {
    // Parse user info from JWT token
    const token = getAccessToken();
    if (!token) {
      throw new Error('Not authenticated');
    }

    try {
      const payload = JSON.parse(atob(token.split('.')[1]));
      return {
        id: parseInt(payload.sub, 10),
        username: payload.username,
        email: '',
        role: payload.role as 'Root' | 'Admin' | 'User',
        created_at: '',
        updated_at: '',
      };
    } catch (error) {
      throw new Error('Failed to parse user information from token');
    }
  },

  // Admin API methods
  async getAdminSettingsTabs(): Promise<AdminSettingsTabsResponse> {
    const response = await authenticatedFetch(`${API_BASE_URL}/admin/settings/tabs`);
    if (!response.ok) {
      throw new Error('Failed to get settings tabs');
    }
    return response.json();
  },

  async updateAdminSettings(
    settings: AdminSettingsUpdateRequest
  ): Promise<AdminSettingsTabsResponse> {
    const response = await authenticatedFetch(`${API_BASE_URL}/admin/settings`, {
      method: 'PUT',
      body: JSON.stringify(settings),
    });
    if (!response.ok) {
      throw new Error('Failed to update settings');
    }
    return response.json();
  },


  async getAdminUsers(): Promise<AdminUserListResponse[]> {
    const response = await authenticatedFetch(`${API_BASE_URL}/admin/users`);
    if (!response.ok) {
      throw new Error('Failed to get users');
    }
    return response.json();
  },

  async banUser(userId: number, banned: boolean): Promise<void> {
    const response = await authenticatedFetch(
      `${API_BASE_URL}/admin/users/${userId}/ban`,
      {
        method: 'POST',
        body: JSON.stringify({ banned }),
      }
    );
    if (!response.ok) {
      throw new Error('Failed to update user ban status');
    }
  },

  async resetUserPassword(
    userId: number,
    newPassword: string
  ): Promise<AdminResetPasswordResponse> {
    const response = await authenticatedFetch(
      `${API_BASE_URL}/admin/users/${userId}/reset-password`,
      {
        method: 'POST',
        body: JSON.stringify({ new_password: newPassword }),
      }
    );
    if (!response.ok) {
      throw new Error('Failed to reset password');
    }
    return response.json();
  },

  async getAdminPosts(): Promise<AdminPostListResponse[]> {
    const response = await authenticatedFetch(`${API_BASE_URL}/admin/posts`);
    if (!response.ok) {
      throw new Error('Failed to get posts');
    }
    const data = await response.json();
    return data.map((item: any) => ({
      ...item,
      post: {
        ...item.post,
        id: String(item.post.id),
      },
    }));
  },

  async adminDeletePost(postId: string): Promise<void> {
    const response = await authenticatedFetch(
      `${API_BASE_URL}/admin/posts/${postId}`,
      {
        method: 'DELETE',
      }
    );
    if (!response.ok) {
      throw new Error('Failed to delete post');
    }
  },

  async getAdminPlugins(): Promise<AdminPluginListResponse[]> {
    const response = await authenticatedFetch(`${API_BASE_URL}/admin/plugins`);
    if (!response.ok) {
      throw new Error('Failed to get plugins');
    }
    return response.json();
  },

  async updateAdminPlugin(
    pluginId: number,
    update: AdminPluginUpdateRequest
  ): Promise<AdminPluginEnableResponse> {
    const response = await authenticatedFetch(
      `${API_BASE_URL}/admin/plugins/${pluginId}`,
      {
        method: 'PUT',
        body: JSON.stringify(update),
      }
    );
    if (!response.ok) {
      throw new Error(await errorMessage(response, 'Failed to update plugin'));
    }
    return response.json();
  },

  async getPluginPermissions(pluginId: string): Promise<PluginPermissionsResponse> {
    const response = await authenticatedFetch(
      `${API_BASE_URL}/admin/plugins/${pluginId}/permissions`
    );
    if (!response.ok) {
      throw new Error('Failed to get plugin permissions');
    }
    return response.json();
  },

  async updatePluginPermissions(
    pluginId: string,
    permissions: UpdatePluginPermissionsRequest
  ): Promise<void> {
    const response = await authenticatedFetch(
      `${API_BASE_URL}/admin/plugins/${pluginId}/permissions`,
      {
        method: 'PUT',
        body: JSON.stringify(permissions),
      }
    );
    if (!response.ok) {
      throw new Error('Failed to update plugin permissions');
    }
  },

  async reviewPluginPermissions(
    pluginId: string,
    approvedPermissions: Record<string, boolean>
  ): Promise<void> {
    const response = await authenticatedFetch(
      `${API_BASE_URL}/admin/plugins/${pluginId}/review-permissions`,
      {
        method: 'POST',
        body: JSON.stringify({ approved_permissions: approvedPermissions }),
      }
    );
    if (!response.ok) {
      throw new Error(await errorMessage(response, 'Failed to review plugin permissions'));
    }
  },

  async uninstallPlugin(pluginId: number): Promise<void> {
    const response = await authenticatedFetch(
      `${API_BASE_URL}/admin/plugins/${pluginId}`,
      {
        method: 'DELETE',
      }
    );
    if (!response.ok) {
      throw new Error('Failed to uninstall plugin');
    }
  },

  async uploadPlugin(formData: FormData): Promise<void> {
    const token = getAccessToken();
    const response = await fetch(`${API_BASE_URL}/admin/plugins/upload`, {
      method: 'POST',
      headers: {
        ...(token && { Authorization: `Bearer ${token}` }),
      },
      body: formData,
    });

    if (!response.ok) {
      throw new Error(await errorMessage(response, 'Failed to upload plugin'));
    }
  },

  async getPluginSettings(pluginId: string): Promise<PluginSetting[]> {
    const response = await authenticatedFetch(
      `${API_BASE_URL}/admin/plugins/${encodeURIComponent(pluginId)}/settings`
    );
    if (!response.ok) {
      throw new Error(await errorMessage(response, 'Failed to load the settings'));
    }
    return response.json();
  },

  // Settings that are not mentioned stay the same, and an empty text removes a value
  async updatePluginSettings(
    pluginId: string,
    changes: Record<string, string>
  ): Promise<PluginSetting[]> {
    const response = await authenticatedFetch(
      `${API_BASE_URL}/admin/plugins/${encodeURIComponent(pluginId)}/settings`,
      { method: 'PUT', body: JSON.stringify(changes) }
    );
    if (!response.ok) {
      throw new Error(await errorMessage(response, 'Failed to save the settings'));
    }
    return response.json();
  },

  async getMedia(): Promise<MediaOverview> {
    const response = await authenticatedFetch(`${API_BASE_URL}/admin/media`);
    if (!response.ok) {
      throw new Error(await errorMessage(response, 'Failed to load the media storage'));
    }
    return response.json();
  },

  async getMediaFiles(page: number, unused: boolean): Promise<MediaFilePage> {
    const response = await authenticatedFetch(
      `${API_BASE_URL}/admin/media/files?page=${page}&unused=${unused}`
    );
    if (!response.ok) {
      throw new Error(await errorMessage(response, 'Failed to load the files'));
    }
    return response.json();
  },

  async deleteMediaFile(name: string): Promise<void> {
    const response = await authenticatedFetch(
      `${API_BASE_URL}/admin/media/files/${encodeURIComponent(name)}`,
      { method: 'DELETE' }
    );
    if (!response.ok) {
      throw new Error(await errorMessage(response, 'Failed to delete the file'));
    }
  },

  async testMediaStore(): Promise<string> {
    const response = await authenticatedFetch(`${API_BASE_URL}/admin/media/test`, { method: 'POST' });
    if (!response.ok) {
      throw new Error(await errorMessage(response, 'The test failed'));
    }
    return (await response.json()).url;
  },

  async moveMedia(after?: string): Promise<MediaBatch> {
    const response = await authenticatedFetch(`${API_BASE_URL}/admin/media/move`, {
      method: 'POST',
      body: JSON.stringify({ after }),
    });
    if (!response.ok) {
      throw new Error(await errorMessage(response, 'Failed to move the files'));
    }
    return response.json();
  },

  async updateMediaAddresses(after?: string): Promise<MediaBatch> {
    const response = await authenticatedFetch(`${API_BASE_URL}/admin/media/addresses`, {
      method: 'POST',
      body: JSON.stringify({ after }),
    });
    if (!response.ok) {
      throw new Error(await errorMessage(response, 'Failed to update the addresses'));
    }
    return response.json();
  },

  async getMarketplace(): Promise<MarketplaceListing[]> {
    const response = await authenticatedFetch(`${API_BASE_URL}/admin/marketplace`);
    if (!response.ok) {
      throw new Error(await errorMessage(response, 'Failed to load the marketplace'));
    }
    return response.json();
  },

  async installFromMarketplace({ kind, id, version }: MarketplaceListing): Promise<InstallOutcome> {
    const response = await authenticatedFetch(`${API_BASE_URL}/admin/marketplace/install`, {
      method: 'POST',
      body: JSON.stringify({ kind, id, version }),
    });
    if (!response.ok) {
      throw new Error(await errorMessage(response, 'Failed to install'));
    }
    return (await response.json()).result;
  },

  async getThemes(): Promise<ThemeInfo[]> {
    const response = await authenticatedFetch(`${API_BASE_URL}/admin/themes`);
    if (!response.ok) {
      throw new Error(await errorMessage(response, 'Failed to load themes'));
    }
    return response.json();
  },

  async uploadTheme(file: File): Promise<void> {
    const body = new FormData();
    body.append('theme', file);
    const token = getAccessToken();
    const response = await fetch(`${API_BASE_URL}/admin/themes/upload`, {
      method: 'POST',
      headers: { ...(token && { Authorization: `Bearer ${token}` }) },
      body,
    });
    if (!response.ok) {
      throw new Error(await errorMessage(response, 'Failed to upload the theme'));
    }
  },

  async removeTheme(id: string): Promise<void> {
    const response = await authenticatedFetch(
      `${API_BASE_URL}/admin/themes/${encodeURIComponent(id)}`,
      { method: 'DELETE' }
    );
    if (!response.ok) {
      throw new Error(await errorMessage(response, 'Failed to remove the theme'));
    }
  },

  async getContentTypes(): Promise<ContentType[]> {
    const response = await authenticatedFetch(`${API_BASE_URL}/content-types`);
    if (!response.ok) {
      throw new Error('Failed to load content types');
    }
    return response.json();
  },

  async saveContentType(type: ContentType): Promise<void> {
    const response = await authenticatedFetch(
      `${API_BASE_URL}/admin/content-types/${encodeURIComponent(type.id)}`,
      { method: 'PUT', body: JSON.stringify(type) }
    );
    if (!response.ok) {
      throw new Error(await errorMessage(response, 'Failed to save the content type'));
    }
  },

  async deleteContentType(id: string): Promise<void> {
    const response = await authenticatedFetch(
      `${API_BASE_URL}/admin/content-types/${encodeURIComponent(id)}`,
      { method: 'DELETE' }
    );
    if (!response.ok) {
      throw new Error(await errorMessage(response, 'Failed to delete the content type'));
    }
  },

  // Access for scripts and other apps
  async getAccess(): Promise<AccessOverview> {
    const response = await authenticatedFetch(`${API_BASE_URL}/admin/access`);
    if (!response.ok) {
      throw new Error(await errorMessage(response, 'Failed to load API access'));
    }
    return response.json();
  },

  async createApiToken(
    name: string,
    scopes: string[],
    expiresInDays: number | null
  ): Promise<string> {
    const response = await authenticatedFetch(`${API_BASE_URL}/admin/access/tokens`, {
      method: 'POST',
      body: JSON.stringify({ name, scopes, expires_in_days: expiresInDays }),
    });
    if (!response.ok) {
      throw new Error(await errorMessage(response, 'Failed to create the token'));
    }
    return (await response.json()).token;
  },

  async deleteApiToken(id: number): Promise<void> {
    const response = await authenticatedFetch(`${API_BASE_URL}/admin/access/tokens/${id}`, {
      method: 'DELETE',
    });
    if (!response.ok) {
      throw new Error(await errorMessage(response, 'Failed to revoke the token'));
    }
  },

  async createApiApp(name: string, redirectUris: string[]): Promise<void> {
    const response = await authenticatedFetch(`${API_BASE_URL}/admin/access/apps`, {
      method: 'POST',
      body: JSON.stringify({ name, redirect_uris: redirectUris }),
    });
    if (!response.ok) {
      throw new Error(await errorMessage(response, 'Failed to register the app'));
    }
  },

  async deleteApiApp(id: string): Promise<void> {
    const response = await authenticatedFetch(`${API_BASE_URL}/admin/access/apps/${id}`, {
      method: 'DELETE',
    });
    if (!response.ok) {
      throw new Error(await errorMessage(response, 'Failed to remove the app'));
    }
  },

  // `search` is the query string that the app sent the browser with
  async getAuthorization(search: string): Promise<AuthorizationInfo> {
    const response = await authenticatedFetch(
      `${API_BASE_URL}/admin/access/authorization${search}`
    );
    if (!response.ok) {
      throw new Error(await errorMessage(response, 'This request is not valid'));
    }
    return response.json();
  },

  async decideAuthorization(search: string, approve: boolean): Promise<string> {
    const request = Object.fromEntries(new URLSearchParams(search));
    const response = await authenticatedFetch(`${API_BASE_URL}/admin/access/authorization`, {
      method: 'POST',
      body: JSON.stringify({ ...request, approve }),
    });
    if (!response.ok) {
      throw new Error(await errorMessage(response, 'Something went wrong'));
    }
    return (await response.json()).redirect_to;
  },

  // OpenAI API methods
  async getOpenAIApiKeys(): Promise<OpenAIApiKeyResponse[]> {
    const response = await authenticatedFetch(`${API_BASE_URL}/admin/openai/keys`);
    if (!response.ok) {
      throw new Error('Failed to get OpenAI API keys');
    }
    return response.json();
  },

  async createOpenAIApiKey(
    request: CreateOpenAIApiKeyRequest
  ): Promise<OpenAIApiKeyResponse> {
    const response = await authenticatedFetch(`${API_BASE_URL}/admin/openai/keys`, {
      method: 'POST',
      body: JSON.stringify(request),
    });
    if (!response.ok) {
      throw new Error('Failed to create OpenAI API key');
    }
    return response.json();
  },

  async updateOpenAIApiKey(
    keyId: number,
    request: UpdateOpenAIApiKeyRequest
  ): Promise<OpenAIApiKeyResponse> {
    const response = await authenticatedFetch(
      `${API_BASE_URL}/admin/openai/keys/${keyId}`,
      {
        method: 'PUT',
        body: JSON.stringify(request),
      }
    );
    if (!response.ok) {
      throw new Error('Failed to update OpenAI API key');
    }
    return response.json();
  },

  async deleteOpenAIApiKey(keyId: number): Promise<void> {
    const response = await authenticatedFetch(
      `${API_BASE_URL}/admin/openai/keys/${keyId}`,
      {
        method: 'DELETE',
      }
    );
    if (!response.ok) {
      throw new Error('Failed to delete OpenAI API key');
    }
  },

  async testOpenAIApiKey(keyId: number): Promise<TestOpenAIApiKeyResponse> {
    const response = await authenticatedFetch(
      `${API_BASE_URL}/admin/openai/keys/${keyId}/test`,
      {
        method: 'POST',
      }
    );
    if (!response.ok) {
      throw new Error('Failed to test OpenAI API key');
    }
    return response.json();
  },

  async listOpenAIModels(keyId: number): Promise<ListOpenAIModelsResponse> {
    const response = await authenticatedFetch(
      `${API_BASE_URL}/admin/openai/keys/${keyId}/models`
    );
    if (!response.ok) {
      throw new Error('Failed to list OpenAI models');
    }
    return response.json();
  },

  async setDefaultModel(
    keyId: number,
    request: SetDefaultModelRequest
  ): Promise<OpenAIApiKeyResponse> {
    const response = await authenticatedFetch(
      `${API_BASE_URL}/admin/openai/keys/${keyId}/models`,
      {
        method: 'POST',
        body: JSON.stringify(request),
      }
    );
    if (!response.ok) {
      throw new Error('Failed to set default model');
    }
    return response.json();
  },
};
