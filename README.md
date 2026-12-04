# RustPress

A modern, pluggable Content Management System (CMS) built with Rust and React. RustPress is designed to be extensible, performant, and developer-friendly, with a focus on modularity and plugin architecture.

## 🎯 Project Vision

RustPress aims to be a fully pluggable CMS system that allows developers to extend functionality through a robust plugin ecosystem. The project is being developed in phases, with each phase building upon the previous foundation.

## 📋 Development Roadmap

### ✅ Phase 1: Core CMS Functionality (Current)

We are currently implementing the fundamental CMS features:

- **Content Management**
  - Blog post creation, editing, and deletion
  - Markdown support with syntax highlighting
  - Category organization
  - Draft system with auto-save
  - Version history and restoration

- **User Management**
  - JWT-based authentication
  - Role-based access control (Root, Admin, User)
  - User profile management

- **Media Management**
  - Upload of images, documents, audio, video and archives
  - Storage on the server, or in S3 and compatible services with a plugin

- **Admin Panel**
  - Settings management
  - User management (view, ban/unban, reset password)
  - Post management (view all posts, delete any post)
  - Plugin management (enable/disable, reserved for future plugin system)

- **API & Documentation**
  - RESTful API with OpenAPI/Swagger documentation
  - Admin API endpoints at `/api/admin/*`
  - Comprehensive error handling
  - Request/response logging

### ✅ Phase 2: Plugin System & AI Integration (Current)

The current phase implements:

- **Plugin Architecture**
  - ✅ RPK package format (.rpk ZIP files)
  - ✅ TOML manifest with required/optional permissions
  - ✅ Permission-based access control with granular management
  - ✅ Hook system (action/filter pattern like WordPress)
  - ✅ Plugin lifecycle management (install, enable/disable)
  - ✅ Plugin manager with async hook execution
  - ✅ Permission denied error handling and graceful degradation
  - ✅ Sandboxed WebAssembly runtime with a versioned plugin API

- **AI Integration**
  - AI-powered content generation
  - Smart content suggestions
  - Automated tagging and categorization
  - Content optimization recommendations

### 🔮 Phase 3: Plugin Center & Admin Panel (Future)

Future enhancements include:

- **Plugin Center**
  - Plugin marketplace
  - Plugin discovery and installation
  - Version management
  - Community ratings and reviews

- **Admin Panel**
  - Comprehensive dashboard
  - System configuration
  - Plugin management interface
  - Analytics and reporting
  - User activity monitoring

- **Theme Marketplace**
  - Theme discovery and installation
  - Live preview

## 🎨 Themes

Public pages are rendered on the server by a theme, so search engines and link previews see the full content. Themes contain templates, CSS and settings but no code. See [THEMES.md](THEMES.md) to make one.

## 🛒 Marketplace

Plugins and themes can be installed and updated under **Admin > Marketplace**. The catalog is the GitHub repository [rustpress/marketplace](https://github.com/rustpress/marketplace), where packages are submitted as pull requests.

- The catalog contains the SHA-256 of every package, so a file that was replaced after the review is refused.
- The permissions of a plugin are shown before it is installed, and must match the package.
- If an update needs more permissions, the plugin stops until you approve them.
- Nothing is updated automatically.

To use another catalog, set `MARKETPLACE_URL` to its `index.json`.

## 🧩 Content Types

Besides blog posts, a site can have projects, talks, products or anything else with its own fields and address. A `project` type is included as a starting point for portfolios. Manage types under **Admin > Content types**, or let a plugin define them:

```toml
[[package.metadata.rustpress.content-types]]
id = "event"
label = "Event"
plural_label = "Events"
slug = "events"                # /events and /events/<id>
fields = [
    { name = "starts_on", label = "Date", type = "date", required = true },
    { name = "tickets", label = "Tickets", type = "url" },
]
```

Field types are `text`, `textarea`, `url`, `image`, `number`, `boolean`, `date`, `select` (with `options`) and `list`. The server checks every value. If a plugin is disabled, its entries are hidden but not deleted.

[`plugin_samples/products`](plugin_samples/products) is an example that adds products with a price and a payment link, and checks them before they are published.

## ✍️ Writing

The React app in `frontend` is only for writing: sign in at `/write`. Set **Site URL** under Admin > Settings to enable the RSS feed (`/feed.xml`), the sitemap and canonical links.

## 🖼️ Media

Uploaded files are stored on the server. The plugin [S3 Storage](https://github.com/rustpress/s3-storage) stores them in Amazon S3, Cloudflare R2 or another compatible service instead, and the browser sends them there directly. **Admin > Media** lists all files with the entries that use them and can delete them. It also tests the connection, moves existing files, and switches to another CDN. Entries always use `/uploads/<name>`, so they never have to be edited for this.

HTML, SVG and other files that can contain scripts cannot be uploaded.

## 🔑 Publishing with the API

Scripts and other apps can publish entries with a token that has only the permissions you choose. Create tokens and connect apps with OAuth under **Admin > Settings > API access**. AI assistants can manage the content through the built-in MCP server at `/mcp`. See [API.md](API.md).

## 🔑 Sign In with Other Accounts

Plugins can let people sign in with an account on another site, such as Google. They appear on the login pages of the writing app and the admin panel when they are enabled and their settings are complete. Enter the **Site URL** under **Admin > Settings** first, because the other site needs a fixed address to return to.

- Users sign in with their password once and connect the other account under **Account** in the writing app. Accounts that are not connected are refused.
- With **Allow registration** under **Admin > Settings**, anyone can create a user this way. New users have the role User, which can publish posts. This is off by default.
- Users are never matched by email address, because an address can be wrong or pass to someone else.

The plugin only says whose account it is. The server protects the sign-in with state, PKCE and a signed cookie, decides which user it is, and creates the tokens. Plugins cannot change the login page or see passwords.

## 🔌 Plugin System

RustPress features a comprehensive plugin system using RPK (RustPress Plugin) packages. RPK is a ZIP-based format containing plugin code, assets, and a TOML manifest with explicit permission declarations.

### RPK Package Format

RPK packages are ZIP files with `.rpk` extension containing:

```
plugin.rpk/
├── manifest.toml          # Plugin manifest (TOML format)
├── plugin.wasm           # WebAssembly plugin binary
├── frontend/             # Frontend assets (future use)
│   └── static/
├── admin_frontend/       # Admin assets (future use)
│   └── static/
└── assets/               # Plugin-specific assets
```

### Plugin Manifest (TOML)

`cargo rustpress plugin pack` generates the manifest from `Cargo.toml`:

```toml
[package]
id = "com.example.editor"
name = "editor"
version = "1.0.0"

[plugin]
api = "1.0"                          # plugin API it was built for
hooks = ["filter_post_published"]

[permissions]
required = ["post:write", "ai:chat"]
optional = ["post:list_category"]
```

### Permission System

Plugins use a two-tier permission system:

#### Required Permissions
- Automatically granted when plugin is enabled
- Cannot be revoked by administrators
- Essential for plugin core functionality
- Examples: `fs:read-assets`, `post:read`

#### Optional Permissions
- Must be explicitly granted by administrators
- Can be enabled/disabled per plugin
- For enhanced features that users may want to control
- Examples: `ai:summary`, `net:unsplash`

### Available Permissions

| Permission | Allows |
|---|---|
| `post:write` | Receiving and changing new posts |
| `post:list_category` | Listing categories |
| `ai:chat` | Sending AI requests |
| `ai:list_models` | Listing AI models |
| `ai:usage` | Receiving the token usage of all plugins |
| `user:login` | Deciding which connected user someone signs in as |
| `http:<host>` | Sending requests and the browser to one host over HTTPS, such as `http:api.example.com` |
| `http:settings` | The same for servers that the administrator enters in settings of the type `url` |
| `media:store` | Deciding where uploaded files are stored |

### Permission Inflation Detection

RustPress implements **Permission Inflation Detection** to prevent plugins from gaining unauthorized permissions during updates. This security mechanism:

1. **Compares Versions**: Analyzes permission differences between current and new versions
2. **Detects Inflation**: Identifies new required or optional permissions
3. **Requires Review**: Suspends plugin activation until administrator approval
4. **Maintains Security**: Ensures no permission creep without explicit consent

#### Update Flow

```
Plugin Update → Permission Analysis → Needs Review? → Admin Approval → Activation
     ↓                ↓                    ↓              ↓            ↓
  Upload RPK      Compare manifests    If new perms    Review UI    Enable plugin
```

#### Example Scenario

**Plugin v1.0.0** (currently installed):
```toml
permissions = ["post:read"]
```

**Plugin v2.0.0** (update):
```toml
permissions = ["post:read", "ai:summary"]  # NEW: ai:summary
[optional_permissions]
"ai:chat" = "Advanced AI features"  # NEW: optional permission
```

**Result**: Plugin status becomes `pending_review`, administrator must approve new permissions before plugin can be enabled.

#### Administrator Review Interface

When a plugin requires permission review, administrators see:
- ✅ Currently granted permissions (grayed out)
- ⚠️ New required permissions (must be approved)
- 🔄 New optional permissions (can be toggled)
- 📋 Permission descriptions and rationale

Only after explicit approval does the plugin become active with the new permissions.

### Hook System

> Hooks are permission-checked. A package that registers an unknown hook, or a hook whose permission it does not declare, is rejected on upload. The table lists all hooks that the server calls.

Filters run before something happens and can change it. Actions are notifications.

| Hook | Permission | When |
|---|---|---|
| `filter_post_published` | `post:write` | Before a new entry of any content type is saved, but not when one is edited. An error stops it from being published and is shown to the author |
| `action_ai_token_used` | `ai:usage` | After any plugin uses AI |
| `store_media` | `media:store` | When a file is uploaded or moved. The plugin returns where to send it and where it can be read. Needs plugin API 1.1 |
| `delete_media` | `media:store` | When an administrator deletes a file that the plugin stored. The plugin returns where to send the request. Needs plugin API 1.2 |
| `start_login` | `user:login` | When someone chooses to sign in with the plugin. The plugin returns where to send the browser. Needs plugin API 1.3 |
| `finish_login` | `user:login` | When that person comes back. The plugin finds out whose account it is. Needs plugin API 1.3 |

### Security Gatekeeper System

RustPress implements a **Host-Side Truth** security model to prevent data leakage vulnerabilities. The system validates plugin permissions against hook requirements at installation and load time.

#### Security Validation Process

1. **Upload**: The package is parsed in memory. Unsafe paths, oversized files, invalid IDs, unknown hooks and hooks without a declared permission are rejected.
2. **Load**: The package must match the installed plugin's ID and version.
3. **Runtime**: Permissions are checked before each hook call and in host functions that expose AI or categories.

#### Resource Limits

Each hook call runs in a fresh instance with a 64 MiB memory limit, a CPU budget and a 120 second timeout. A plugin that exceeds them fails that call without affecting the server.

### Plugin API and Compatibility

The interface is defined in [`wit/`](wit) as `rustpress:plugin`. A plugin includes everything the server offers and exports only the hooks it handles:

```rust
wit_bindgen::generate!({
    path: "wit",
    inline: r#"
        package example:shout;
        world plugin {
            include rustpress:plugin/imports@1.0.0;
            export rustpress:plugin/filter-post-published@1.0.0;
        }
    "#,
    world: "example:shout/plugin",
    generate_all,
});

use exports::rustpress::plugin::filter_post_published::{Guest, PostDraft};

struct Plugin;

impl Guest for Plugin {
    fn handle(post: &PostDraft) -> Result<(), String> {
        post.set_title(&post.title().to_uppercase());
        Ok(())
    }
}

export!(Plugin);
```

Plugins built for 1.0 keep working on every 1.x server. This holds because 1.x releases only add functions, every hook is optional, and data is passed as resources with methods rather than records. The rules are in [`wit/world.wit`](wit/world.wit), and `cargo test` checks them by loading [plugins compiled for past versions](core/plugin-api-tests).

Version 1.1 added settings and the hook `store_media`. Version 1.2 added the hook `delete_media`. Version 1.3 added `http` requests and the hooks to sign in.

A plugin that needs a newer API than the server provides is refused on upload, with a message asking to update RustPress.

### Plugin Development

RustPress provides a command-line tool `cargo-rustpress` for plugin development, allowing you to create, build, and package plugins easily.

#### Prerequisites

Before developing plugins, ensure you have:

- **Rust toolchain**: Install from [rustup.rs](https://rustup.rs/)
- **wasm32-wasip2 target**: Install with `rustup target add wasm32-wasip2`
- **cargo-rustpress**: Install from [crates.io](https://crates.io/crates/cargo-rustpress). The `rustpress` and `rustpress-cli` crates on crates.io are unrelated projects

```bash
# Install wasm32-wasip2 target
rustup target add wasm32-wasip2

# Install cargo-rustpress
cargo install --locked cargo-rustpress
```

#### Creating a New Plugin

Use the `cargo rustpress plugin new` command to create a new plugin from template:

```bash
cargo rustpress plugin new my_plugin
```

This command creates:
- Complete project structure with Cargo.toml
- Plugin source code (`src/lib.rs`)
- WIT interface definitions (`wit/`)
- Logger utilities (`src/logger.rs`)
- README and configuration files

The generated plugin includes:
- Basic hook registration
- Permission declarations
- Example implementations for common hooks
- Ready-to-build structure

#### Building Plugins

Navigate to your plugin directory and build:

```bash
cd my_plugin

# Debug build
cargo rustpress plugin build

# Release build (optimized)
cargo rustpress plugin build --release
```

The build process:
1. Compiles your plugin to WebAssembly (wasm32-wasip2 target)
2. Generates `manifest.toml` from your `Cargo.toml` metadata
3. Creates `plugin.wasm` binary

#### Packaging Plugins

Package your built plugin into an RPK file for distribution:

```bash
# Debug build and pack
cargo rustpress plugin pack

# Release build and pack
cargo rustpress plugin pack --release

# Pack to specific directory
cargo rustpress plugin pack --release --output-dir ./dist
```

The RPK package contains:
- `manifest.toml`: Plugin metadata and permissions
- `plugin.wasm`: Compiled WebAssembly binary
- Additional assets (future use)

#### Plugin Configuration

Configure your plugin through `Cargo.toml`:

```toml
[package]
name = "my_plugin"
version = "1.0.0"
description = "My awesome plugin"

[package.metadata.rustpress]
# Plugin title (optional)
title = "My Awesome Plugin"
# Plugin package ID
package-id = "com.example.my_plugin"
# Plugin icon (future use)
icon = "icon.png"
# Registered hooks (currently called without permission checks)
hooks = ["action_post_published", "filter_post_content"]
# Permissions
[package.metadata.rustpress.permissions]
required = ["post:read"]
optional = ["ai:summary", "upload:write"]

# Settings that the administrator fills in under Admin > Plugins (API 1.1)
[[package.metadata.rustpress.settings]]
name = "api_key"
label = "API key"
type = "secret"
required = true
```

Settings have the type `text`, `url`, `secret`, `select` or `checkbox`. Plugins read them with `settings::get("api_key")`. A secret is never sent to the browser again.

Plugins with the hooks `start_login` and `finish_login` also need a label for the login page:

```toml
[package.metadata.rustpress.login]
label = "Google"
```

#### Example Plugin Structure

```
my_plugin/
├── Cargo.toml          # Plugin configuration and metadata
├── src/
│   ├── lib.rs          # Main plugin code
│   └── logger.rs       # Logging utilities
├── wit/                # WebAssembly Interface Types
│   ├── world.wit
│   ├── hooks.wit
│   └── ...
├── README.md           # Plugin documentation
└── .gitignore
```

#### Next Steps After Packaging

Once you have your `.rpk` file:

1. **Upload to RustPress**: Use the admin interface or API to upload your plugin
2. **Grant Permissions**: Configure optional permissions through the admin panel
3. **Enable Plugin**: Activate your plugin to start using it
4. **Monitor**: Check logs and metrics for plugin activity

#### Development Tips

- **Test Locally**: Use `cargo test` to run unit tests
- **Debug Builds**: Use debug builds during development for better error messages
- **Permission Testing**: Test with different permission combinations
- **Hook Registration**: Ensure your hooks are properly registered in the manifest
- **Error Handling**: Implement proper error handling for permission denials

### Installation & Management

#### Installing Plugins

Upload RPK files through the admin interface or API:

```bash
POST /api/admin/plugins
{
  "rpk_data": "base64-encoded-rpk-file",
  "permission_grants": {
    "ai:summary": true,
    "net:unsplash": false
  }
}
```

During installation:
1. RPK file is validated and extracted
2. Manifest is parsed and permissions initialized
3. Required permissions are automatically granted
4. Optional permissions use provided grants (default: false)

#### Permission Management

Administrators can manage optional permissions through the admin interface:

```bash
GET /api/admin/plugins/{plugin_id}/permissions
PUT /api/admin/plugins/{plugin_id}/permissions
{
  "permissions": {
    "ai:summary": true,
    "net:unsplash": true
  }
}
```

#### Runtime Behavior

Plugins handle permission denials gracefully:

```rust
// Plugin code example
match host_api.ai_chat(messages) {
    Ok(result) => {
        // Success: use AI features
        apply_summary(result);
    }
    Err(PermissionDeniedError { .. }) => {
        // Graceful degradation: skip AI features
        show_basic_interface();
    }
}
```

## 🛠️ Technology Stack

### Backend
- **Rust** - Core application language
- **Axum** - Web framework
- **SeaORM** - ORM for database operations
- **PostgreSQL** - Primary database
- **JWT** - Authentication tokens
- **Tokio** - Async runtime

### Frontend
- **React 19** - UI framework
- **TypeScript** - Type safety
- **Tailwind CSS** - Styling
- **Vite** - Build tool
- **React Markdown** - Markdown rendering

**Note**: The project uses two separate frontend applications:
- `frontend/` - Main user-facing blog interface
- `admin-frontend/` - Standalone admin panel for system administration

### DevOps
- **Docker** - Containerization
- **Docker Compose** - Multi-container orchestration
- **GitHub Actions** - CI/CD pipeline

## 🚀 Quick Start

### Prerequisites

- Rust 1.100+ ([Install Rust](https://www.rust-lang.org/tools/install))
- Node.js 20+ ([Install Node.js](https://nodejs.org/))
- PostgreSQL 16+ ([Install PostgreSQL](https://www.postgresql.org/download/))

### Local Development

1. **Clone the repository**
   ```bash
   git clone https://github.com/goagain/rustpress
   cd rustpress
   ```

2. **Set up the database**
   ```bash
   # Create a PostgreSQL database
   createdb rustpress
   ```

3. **Configure environment variables**
   ```bash
   # Create a .env file (optional, can also use environment variables directly)
   DATABASE_URL=postgres://postgres:password@localhost:5432/rustpress
   JWT_SECRET=<output of: openssl rand -hex 32>
   ROOT_PASSWORD=<at least 12 characters>
   STORAGE_DIR=uploads
   RUST_LOG=info
   METRICS_USERNAME=admin
   METRICS_PASSWORD=metrics_password
   ```

   ### Environment Variables Reference

   | Variable | Required | Default | Description |
   |----------|----------|---------|-------------|
   | `DATABASE_URL` | ✅ | `postgres://postgres:password@localhost:5432/rustpress` | PostgreSQL connection string |
   | `JWT_SECRET` | ✅ | - | JWT signing secret, at least 32 characters. Docker Compose requires it; otherwise a random one is used until restart |
   | `ROOT_PASSWORD` | ❌ | - | Root password for first startup, at least 12 characters (generated and printed once if not set) |
   | `STORAGE_DIR` | ❌ | `uploads` | Directory for uploaded files |
   | `RUST_LOG` | ❌ | `info` | Log level (trace, debug, info, warn, error) |
   | `METRICS_USERNAME` | ❌ | - | Username for Prometheus metrics basic authentication |
   | `METRICS_PASSWORD` | ❌ | - | Password for Prometheus metrics basic authentication |

4. **Run database migrations**
   ```bash
   cd rustpress-migration
   cargo build --release --bin rustpress-migrate
   ./target/release/rustpress-migrate up
   ```

5. **Start the backend**
   ```bash
   cargo run
   ```

6. **Start the frontend** (in a new terminal)
   ```bash
   cd frontend
   npm install
   npm run dev
   ```

7. **Start the admin frontend** (optional, in another terminal)
   ```bash
   cd admin-frontend
   npm install
   npm run dev
   ```

8. **Access the application**
   - Main Frontend: http://localhost:5173
   - Admin Frontend: http://localhost:5174
   - API: http://localhost:3000
   - API Docs: http://localhost:3000/swagger-ui

### Docker Deployment

See [README-DOCKER.md](./README-DOCKER.md) for detailed Docker deployment instructions.

```bash
docker-compose up -d
```

## 📁 Project Structure

```
rustpress/
├── src/                    # Rust backend source code
│   ├── api/               # API controllers and routes
│   │   └── admin_controller.rs  # Admin API endpoints
│   ├── auth/              # Authentication middleware
│   ├── dto/               # Data Transfer Objects
│   │   └── admin.rs       # Admin DTOs
│   ├── entity/            # SeaORM entities
│   ├── repository/        # Data access layer
│   ├── storage/           # Storage backend abstraction
│   └── main.rs            # Application entry point
├── frontend/              # Main React frontend (user-facing)
│   └── src/
│       ├── components/    # React components
│       ├── services/      # API client
│       └── utils/         # Utility functions
├── admin-frontend/        # Admin React frontend (separate project)
│   └── src/
│       ├── components/    # Admin components
│       └── services/      # Admin API client
├── rustpress-migration/   # Standalone migration tool
│   └── src/
│       ├── lib.rs        # Migration library
│       └── main.rs       # Migration CLI tool
├── Dockerfile            # Docker build configuration
└── docker-compose.yml   # Docker Compose configuration
```

## 🔐 Authentication

RustPress uses JWT-based authentication with role-based access control:

- **Root** - Full system access
- **Admin** - Administrative privileges
- **User** - Standard user access

Default root user is created on first startup. Set `ROOT_PASSWORD` environment variable to customize the password.

## 📚 API Documentation

Interactive API documentation is available at `/swagger-ui` when the server is running. The OpenAPI specification can be accessed at `/api-doc/openapi.json`.

## 🧪 Development

### Running Tests

```bash
# Backend tests
cargo test

# Frontend tests
cd frontend
npm test
```

### Database Migrations

The project includes a standalone migration tool. See [rustpress-migration/README.md](./rustpress-migration/README.md) for details.

```bash
cd rustpress-migration
cargo build --release --bin rustpress-migrate
./target/release/rustpress-migrate status
./target/release/rustpress-migrate up
```

## 🤝 Contributing

Contributions are welcome! As this project is in active development, please check the roadmap to see what's being worked on. For major changes, please open an issue first to discuss what you would like to change.

## 📝 License

This project is licensed under the MIT License - see the [LICENSE](LICENSE) file for details.

**Why MIT License?**
- Allows commercial use and evaluation, making it easy for potential employers to assess your code
- Simple and permissive, encouraging adoption and contributions
- Widely recognized and trusted in the industry
- Perfect for showcasing your work and building your professional reputation

## 🙏 Acknowledgments

Built with ❤️ using Rust and React.

---

**Note**: This project is under active development. Features and APIs may change without notice. See the roadmap above for planned features and current development status.
