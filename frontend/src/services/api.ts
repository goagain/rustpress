import type { 
  PostResponse, 
  LoginRequest, 
  LoginResponse, 
  LoginProvider,
  Identity,
  User,
  PostVersionResponse,
  PostDraftResponse,
  SaveDraftRequest,
  UpdatePostRequest,
  ContentType,
  CreatePostRequest,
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
  
  const headers = {
    'Content-Type': 'application/json',
    ...(token && { Authorization: `Bearer ${token}` }),
    ...options.headers,
  };

  let response = await fetch(url, { ...options, headers });

  // If token expired, try to refresh
  if (response.status === 401 && token) {
    const newToken = await refreshAccessToken();
    if (newToken) {
      headers.Authorization = `Bearer ${newToken}`;
      response = await fetch(url, { ...options, headers });
    } else {
      clearTokens();
      window.location.href = '/login';
    }
  }

  return response;
};

// Largest file that can be sent through the server
const MAX_SERVER_BYTES = 50 * 1024 * 1024;

const uploadError = async (response: Response): Promise<string> => {
  const data = await response.json().catch(() => null);
  return data?.message || 'The file could not be uploaded';
};

// Send a file to another server. Unlike fetch, this can report the progress.
const send = (
  method: string,
  url: string,
  headers: Record<string, string>,
  file: File,
  onProgress?: (progress: number) => void
): Promise<boolean> =>
  new Promise((resolve) => {
    const request = new XMLHttpRequest();
    request.open(method, url);
    for (const [name, value] of Object.entries(headers)) {
      request.setRequestHeader(name, value);
    }
    request.upload.onprogress = (e) => onProgress?.(e.loaded / e.total);
    request.onload = () => resolve(request.status >= 200 && request.status < 300);
    request.onerror = () => resolve(false);
    request.send(file);
  });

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

  async getIdentities(): Promise<Identity[]> {
    const response = await authenticatedFetch(`${API_BASE_URL}/auth/identities`);
    if (!response.ok) {
      throw new Error('Could not load your connected accounts');
    }
    return response.json();
  },

  /** Returns where the user continues on the other site */
  async connectIdentity(provider: string): Promise<string> {
    const response = await authenticatedFetch(
      `${API_BASE_URL}/auth/external/${encodeURIComponent(provider)}/connect`,
      { method: 'POST' }
    );
    const data = await response.json().catch(() => null);
    if (!response.ok) {
      throw new Error(data?.message || 'Could not connect the account');
    }
    return data.url;
  },

  async disconnectIdentity(provider: string): Promise<void> {
    const response = await authenticatedFetch(
      `${API_BASE_URL}/auth/identities/${encodeURIComponent(provider)}`,
      { method: 'DELETE' }
    );
    if (!response.ok) {
      throw new Error('Could not disconnect the account');
    }
  },

  async getCurrentUser(): Promise<User> {
    // Parse user info from JWT token
    const token = getAccessToken();
    if (!token) {
      throw new Error('Not authenticated');
    }

    try {
      const payload = JSON.parse(atob(token.split('.')[1]));
      // Note: This is a simplified version. In production, you might want to verify the token
      // and fetch full user data from the backend
      return {
        id: parseInt(payload.sub, 10),
        username: payload.username,
        email: '', // Not available in token
        role: payload.role as 'Root' | 'Admin' | 'User',
        created_at: '',
        updated_at: '',
      };
    } catch (error) {
      throw new Error('Failed to parse user information from token');
    }
  },

  // Post related
  async getPosts(): Promise<PostResponse[]> {
    const response = await fetch(`${API_BASE_URL}/posts`);
    if (!response.ok) {
      throw new Error('Failed to get post list');
    }
    const data = await response.json();
    // Convert id from number to string
    return data.map((post: any) => ({
      ...post,
      id: String(post.id),
    }));
  },

  async getPost(id: string | number): Promise<PostResponse> {
    // Backend expects i64, so convert if string
    const postId = typeof id === 'string' ? id : String(id);
    const response = await fetch(`${API_BASE_URL}/posts/${postId}`);
    if (!response.ok) {
      throw new Error('Failed to get post');
    }
    const data = await response.json();
    // Convert id from number to string
    return {
      ...data,
      id: String(data.id),
    };
  },

  async getContentTypes(): Promise<ContentType[]> {
    const response = await authenticatedFetch(`${API_BASE_URL}/content-types`);
    if (!response.ok) {
      throw new Error('Failed to load content types');
    }
    return response.json();
  },

  async createPost(post: CreatePostRequest): Promise<PostResponse> {
    const response = await authenticatedFetch(`${API_BASE_URL}/posts`, {
      method: 'POST',
      body: JSON.stringify(post),
    });

    if (!response.ok) {
      const errorData = await response.json().catch(() => ({}));
      throw new Error(errorData.message || 'Failed to create post');
    }

    const data = await response.json();
    // Convert id from number to string
    return {
      ...data,
      id: String(data.id),
    };
  },

  // Returns the address to use in entries. `onProgress` gets a number from 0 to 1.
  async uploadFile(file: File, onProgress?: (progress: number) => void): Promise<string> {
    const start = await authenticatedFetch(`${API_BASE_URL}/upload/direct`, {
      method: 'POST',
      body: JSON.stringify({ filename: file.name, size: file.size }),
    });
    if (!start.ok) {
      throw new Error(await uploadError(start));
    }
    const { upload } = await start.json();
    let problem = '';

    // The browser sends the file to the external storage, if there is one
    if (upload) {
      if (await send(upload.method, upload.url, upload.headers, file, onProgress)) {
        const finish = await authenticatedFetch(
          `${API_BASE_URL}/upload/direct/${encodeURIComponent(upload.name)}`,
          { method: 'POST' }
        );
        if (finish.ok) {
          return (await finish.json()).url;
        }
        problem = await uploadError(finish);
      } else {
        problem =
          'The external storage did not accept the file from the browser. Check the CORS rules of the bucket.';
      }
    }
    if (file.size > MAX_SERVER_BYTES) {
      throw new Error(problem || 'The file is larger than 50 MB');
    }

    // Through this server, which can also store it externally
    const body = new FormData();
    body.append('file', file);
    const token = getAccessToken();
    const response = await fetch(`${API_BASE_URL}/upload/file`, {
      method: 'POST',
      headers: token ? { Authorization: `Bearer ${token}` } : {},
      body,
    });
    if (!response.ok) {
      throw new Error(await uploadError(response));
    }
    return (await response.json()).url;
  },

  // Post version management
  async getPostVersions(postId: string): Promise<PostVersionResponse[]> {
    const response = await authenticatedFetch(`${API_BASE_URL}/posts/${postId}/versions`);
    if (!response.ok) {
      throw new Error('Failed to get post versions');
    }
    const data = await response.json();
    return data.map((v: any) => ({
      ...v,
      id: String(v.id),
      post_id: String(v.post_id),
    }));
  },

  async getPostVersion(postId: string, versionId: string): Promise<PostVersionResponse> {
    const response = await authenticatedFetch(`${API_BASE_URL}/posts/${postId}/versions/${versionId}`);
    if (!response.ok) {
      throw new Error('Failed to get post version');
    }
    const data = await response.json();
    return {
      ...data,
      id: String(data.id),
      post_id: String(data.post_id),
    };
  },

  async restorePostFromVersion(postId: string, versionId: string): Promise<PostResponse> {
    const response = await authenticatedFetch(`${API_BASE_URL}/posts/${postId}/versions/${versionId}/restore`, {
      method: 'POST',
    });

    if (!response.ok) {
      throw new Error('Failed to restore post from version');
    }

    const data = await response.json();
    return {
      ...data,
      id: String(data.id),
    };
  },

  // Post update
  async updatePost(postId: string, post: UpdatePostRequest): Promise<PostResponse> {
    const response = await authenticatedFetch(`${API_BASE_URL}/posts/${postId}`, {
      method: 'PUT',
      body: JSON.stringify(post),
    });

    if (!response.ok) {
      const errorData = await response.json().catch(() => ({}));
      throw new Error(errorData.message || 'Failed to update post');
    }

    const data = await response.json();
    return {
      ...data,
      id: String(data.id),
    };
  },

  // Draft management
  async saveDraft(draft: SaveDraftRequest): Promise<PostDraftResponse> {
    const response = await authenticatedFetch(`${API_BASE_URL}/drafts`, {
      method: 'POST',
      body: JSON.stringify(draft),
    });

    if (!response.ok) {
      const errorData = await response.json().catch(() => ({}));
      throw new Error(errorData.message || 'Failed to save draft');
    }

    const data = await response.json();
    return {
      ...data,
      id: String(data.id),
      post_id: data.post_id ? String(data.post_id) : null,
    };
  },

  async getDraft(contentType: string, postId?: string): Promise<PostDraftResponse | null> {
    const url = postId 
      ? `${API_BASE_URL}/drafts?post_id=${postId}`
      : `${API_BASE_URL}/drafts?content_type=${encodeURIComponent(contentType)}`;
    
    const response = await authenticatedFetch(url);
    
    if (response.status === 404) {
      return null;
    }

    if (!response.ok) {
      throw new Error('Failed to get draft');
    }

    const data = await response.json();
    return {
      ...data,
      id: String(data.id),
      post_id: data.post_id ? String(data.post_id) : null,
    };
  },

  async deleteDraft(contentType: string, postId?: string): Promise<void> {
    const url = postId 
      ? `${API_BASE_URL}/drafts?post_id=${postId}`
      : `${API_BASE_URL}/drafts?content_type=${encodeURIComponent(contentType)}`;
    
    const response = await authenticatedFetch(url, {
      method: 'DELETE',
    });

    if (!response.ok && response.status !== 404) {
      throw new Error('Failed to delete draft');
    }
  },
};

