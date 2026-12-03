import { useState, useEffect } from 'react';
import { Link } from 'react-router-dom';
import { api } from '../../services/api';
import type {
  AdminPluginListResponse,
} from '../../types';
import { pluginTitle } from '../../types';
import { MarketplacePackages } from './MarketplacePage';
import { PluginPermissionsModal } from './PluginPermissionsModal';

export function PluginsPage() {
  const [plugins, setPlugins] = useState<AdminPluginListResponse[] | null>(null);
  const [loading, setLoading] = useState(false);
  // Increased to load the marketplace again after a change in the installed plugins
  const [marketplaceVersion, setMarketplaceVersion] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const [permissionsModal, setPermissionsModal] = useState<{
    isOpen: boolean;
    pluginId: string;
    pluginName: string;
    pluginStatus: string;
  }>({
    isOpen: false,
    pluginId: '',
    pluginName: '',
    pluginStatus: '',
  });

  useEffect(() => {
    loadPlugins();
  }, []);

  const loadPlugins = async () => {
    try {
      setLoading(true);
      setError(null);
      const data = await api.getAdminPlugins();
      setPlugins(data);
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Failed to load plugins');
    } finally {
      setLoading(false);
    }
  };

  const handleTogglePlugin = async (pluginId: number, enabled: boolean) => {
    try {
      setLoading(true);
      const result = await api.updateAdminPlugin(pluginId, { enabled });

      if (enabled && result.requires_permission_review) {
        // Plugin requires permission review
        const permissionsText = result.new_permissions.join('\n• ');
        const confirmEnable = confirm(
          `This plugin requires new permissions:\n\n• ${permissionsText}\n\nDo you want to enable the plugin anyway? You can manage permissions later.`
        );

        if (!confirmEnable) {
          // Revert the enable action
          await api.updateAdminPlugin(pluginId, { enabled: false });
          await loadPlugins();
          return;
        }
      }

      await loadPlugins();
    } catch (err) {
      alert(`Failed to ${enabled ? 'enable' : 'disable'} plugin: ${err instanceof Error ? err.message : 'Unknown error'}`);
    } finally {
      setLoading(false);
    }
  };

  const handleUninstallPlugin = async (pluginId: number, pluginName: string) => {
    if (!confirm(`Are you sure you want to uninstall "${pluginName}"? This action cannot be undone.`)) {
      return;
    }

    try {
      setLoading(true);
      await api.uninstallPlugin(pluginId);
      await loadPlugins();
      setMarketplaceVersion((version) => version + 1);
    } catch (err) {
      alert(`Failed to uninstall plugin: ${err instanceof Error ? err.message : 'Unknown error'}`);
    } finally {
      setLoading(false);
    }
  };

  const handleManagePermissions = (plugin: AdminPluginListResponse) => {
    setPermissionsModal({
      isOpen: true,
      pluginId: plugin.name, // Use name as ID since that's what we use in backend
      pluginName: plugin.name,
      pluginStatus: plugin.status,
    });
  };

  const handlePermissionsUpdated = () => {
    loadPlugins();
  };

  const handleUploadPlugin = () => {
    const input = document.createElement('input');
    input.type = 'file';
    input.accept = '.rpk';
    input.onchange = (e) => {
      const file = (e.target as HTMLInputElement).files?.[0];
      if (file) {
        handleFileUpload(file);
      }
    };
    input.click();
  };

  const handleFileUpload = async (file: File) => {
    try {
      setLoading(true);
      setError(null);

      const formData = new FormData();
      formData.append('plugin', file);

      await api.uploadPlugin(formData);
      await loadPlugins();
      setMarketplaceVersion((version) => version + 1);
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Failed to upload plugin');
    } finally {
      setLoading(false);
    }
  };

  return (
    <div className="space-y-10">
      <section>
        <div className="mb-4 flex flex-wrap items-center justify-between gap-3">
          <h2 className="text-lg font-medium text-gray-900">Installed plugins</h2>
          <button
            onClick={handleUploadPlugin}
            disabled={loading}
            className="px-4 py-2 rounded-md bg-white border border-gray-300 text-gray-700 text-sm font-medium hover:bg-gray-50 disabled:opacity-50"
          >
            Upload plugin
          </button>
        </div>

        {error && (
          <div role="alert" className="mb-4 p-3 bg-red-50 border border-red-200 text-red-700 rounded">
            {error}
            <button onClick={loadPlugins} className="ml-3 font-medium underline">
              Reload
            </button>
          </div>
        )}
        {!plugins && !error && <p className="text-gray-500">Loading…</p>}
        {plugins?.length === 0 && (
          <p className="text-gray-500">
            No plugins are installed. Install one from the marketplace below, or upload a .rpk file.
          </p>
        )}

        <ul className="grid gap-4 md:grid-cols-2">
          {plugins?.map((plugin) => (
            <li key={plugin.id} className="flex flex-col bg-white rounded-lg shadow p-5">
              <div className="flex items-start justify-between gap-3">
                <h3 className="text-lg font-medium text-gray-900">{pluginTitle(plugin)}</h3>
                <PluginStatus plugin={plugin} />
              </div>
              <p className="text-sm text-gray-500">{plugin.version}</p>
              <p className="mt-3 text-gray-700">{plugin.description}</p>
              <div className="mt-auto pt-4 flex flex-wrap gap-2 text-sm">
                {plugin.status === 'pending_review' ? (
                  <button
                    onClick={() => handleManagePermissions(plugin)}
                    className="px-3 py-1.5 rounded bg-yellow-100 text-yellow-900 hover:bg-yellow-200"
                  >
                    Review permissions
                  </button>
                ) : (
                  <button
                    onClick={() => handleTogglePlugin(plugin.id, !plugin.enabled)}
                    disabled={loading}
                    className={`px-3 py-1.5 rounded disabled:opacity-50 ${
                      plugin.enabled
                        ? 'bg-gray-100 text-gray-800 hover:bg-gray-200'
                        : 'bg-orange-600 text-white hover:bg-orange-700'
                    }`}
                  >
                    {plugin.enabled ? 'Disable' : 'Enable'}
                  </button>
                )}
                {plugin.manifest?.settings?.length > 0 && (
                  <Link
                    to={`/plugins/${encodeURIComponent(plugin.plugin_id)}/settings`}
                    className="px-3 py-1.5 rounded bg-gray-100 text-gray-800 hover:bg-gray-200"
                  >
                    Settings
                  </Link>
                )}
                {plugin.status !== 'pending_review' && (
                  <>
                    <button
                      onClick={() => handleManagePermissions(plugin)}
                      className="px-3 py-1.5 rounded bg-gray-100 text-gray-800 hover:bg-gray-200"
                    >
                      Permissions
                    </button>
                    <button
                      onClick={() => handleUninstallPlugin(plugin.id, pluginTitle(plugin))}
                      disabled={loading}
                      className="px-3 py-1.5 rounded text-red-700 hover:bg-red-50 disabled:opacity-50"
                    >
                      Uninstall
                    </button>
                  </>
                )}
              </div>
            </li>
          ))}
        </ul>
      </section>

      <section>
        <h2 className="mb-4 text-lg font-medium text-gray-900">From the marketplace</h2>
        <MarketplacePackages
          key={marketplaceVersion}
          kind="plugin"
          onlyNew
          onInstalled={loadPlugins}
        />
      </section>

      <PluginPermissionsModal
        pluginId={permissionsModal.pluginId}
        pluginName={permissionsModal.pluginName}
        pluginStatus={permissionsModal.pluginStatus || 'enabled'}
        isOpen={permissionsModal.isOpen}
        onClose={() => setPermissionsModal({ isOpen: false, pluginId: '', pluginName: '', pluginStatus: '' })}
        onPermissionsUpdated={handlePermissionsUpdated}
      />
    </div>
  );
}

function PluginStatus({ plugin }: { plugin: AdminPluginListResponse }) {
  const [label, color] =
    plugin.status === 'pending_review'
      ? ['Needs review', 'bg-yellow-100 text-yellow-800']
      : plugin.enabled
        ? ['Enabled', 'bg-green-100 text-green-800']
        : ['Disabled', 'bg-gray-100 text-gray-800'];
  return <span className={`shrink-0 px-2 py-1 rounded text-xs font-medium ${color}`}>{label}</span>;
}
