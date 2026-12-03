import { createRoot } from 'react-dom/client';
import { BrowserRouter, Routes, Route, Navigate } from 'react-router-dom';
import App, { AuthenticatedApp } from './App';
import { AuthorizePage } from './components/Admin/AuthorizePage';
import { AccessPage } from './components/Admin/Settings/AccessPage';
import { GeneralSettingsPage } from './components/Admin/Settings/GeneralSettingsPage';
import { OpenAISettingsPage } from './components/Admin/Settings/OpenAISettingsPage';
import { UsersPage } from './components/Admin/UsersPage';
import { PostsPage } from './components/Admin/PostsPage';
import { ContentTypesPage } from './components/Admin/ContentTypesPage';
import { MediaPage } from './components/Admin/MediaPage';
import { PluginsPage } from './components/Admin/PluginsPage';
import { PluginSettingsPage } from './components/Admin/PluginSettingsPage';
import { ThemesPage } from './components/Admin/ThemesPage';
import { MarketplacePage } from './components/Admin/MarketplacePage';
import './index.css';

const container = document.getElementById('admin-react-root');

if (!container) {
  throw new Error('Admin React root not found');
}

const root = createRoot(container);
root.render(
  <BrowserRouter basename="/admin">
    <Routes>
      <Route path="/" element={<AuthenticatedApp />}>
        <Route index element={<Navigate to="/settings/general" replace />} />
        <Route path="settings" element={<Navigate to="/settings/general" replace />} />
        <Route path="settings/general" element={<GeneralSettingsPage />} />
        <Route
          path="settings/appearance"
          element={<GeneralSettingsPage key="appearance" tabId="appearance" />}
        />
        <Route path="settings/openai" element={<OpenAISettingsPage />} />
        <Route path="settings/access" element={<AccessPage />} />
        <Route path="users" element={<UsersPage />} />
        <Route path="posts" element={<PostsPage />} />
        <Route path="content-types" element={<ContentTypesPage />} />
        <Route path="media" element={<MediaPage />} />
        <Route path="plugins" element={<PluginsPage />} />
        <Route path="plugins/:id/settings" element={<PluginSettingsPage />} />
        <Route path="themes" element={<ThemesPage />} />
        <Route path="marketplace" element={<MarketplacePage />} />
      </Route>
      <Route
        path="authorize"
        element={
          <App>
            <AuthorizePage />
          </App>
        }
      />
    </Routes>
  </BrowserRouter>
);
