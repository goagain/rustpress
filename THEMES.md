# Themes

A theme controls how public pages look. It contains templates, static files and settings, but no executable code: templates are rendered on the server, and pages are served with a policy that blocks all scripts.

The built-in theme is in [`core/themes/default`](core/themes/default) and is compiled into the server. [`theme_samples/broadside`](theme_samples/broadside) is a smaller example. To make your own, copy one of them to `themes/<id>/` next to the server, change the `id` in `theme.toml`, and activate it under **Admin > Themes**. If a theme is missing or fails to render, the built-in theme is used and the error is logged.

Debug builds reload themes on every request. Release builds load a theme once, so restart the server after changing it.

## Files

```text
themes/my-theme/
  theme.toml
  templates/index.html    required
  templates/*.html
  assets/*                served at /theme/assets/
```

Theme IDs may contain letters, digits, `-` and `_`.

## Templates

Templates use [MiniJinja](https://docs.rs/minijinja), which follows Jinja2 syntax. The first template that exists is used:

| Page | Templates |
|---|---|
| Home | `home.html`, `index.html` |
| List of a content type | `archive-<type>.html`, `archive.html`, `index.html` |
| Category | `category-<slug>.html`, `category.html`, `index.html` |
| Post or other entry | `single-<type>.html`, `single.html`, `index.html` |
| Not found | `404.html`, `index.html` |

For example, `single-project.html` is used for entries of the content type `project`. Blog posts have the type `post`.

| Variable | Contents |
|---|---|
| `site` | `title`, `description`, `url` (may be empty), `language` |
| `theme` | Values of the theme's settings |
| `page` | `kind`, `title`, `description`, `path`, `number`, `total`, `previous_url`, `next_url` |
| `posts` | Posts on this page of a list |
| `post` | The current post on a post page |
| `content_types` | Types with entries, except posts: `id`, `label`, `plural_label`, `url`, `count` |
| `categories` | `name`, `slug`, `url`, `count`, most used first |
| `variables_url` | Stylesheet with the color settings |

A post has `id`, `type`, `title`, `url`, `excerpt`, `category`, `date`, `updated`, `reading_minutes` and, on its own page, `html` (already sanitized).

The fields of its content type are in `post.fields`, for example `post.fields.website`. Fields without a value are missing. To show fields without knowing them, loop over `post.field_list`, where each item has `name`, `label`, `type` and `value`. Links and images are checked by the server, so they are safe to use in `href` and `src`.

| Function | Purpose |
|---|---|
| `get_posts(type=, category=, limit=)` | Fetch entries, newest first. The type is `post` if not given |
| `asset("style.css")` | URL of an asset, with a version for caching |
| `value \| date("%Y-%m-%d")` | Format a date |
| `value \| markdown` | Turn Markdown, such as a text setting, into safe HTML. Needs `api = "1.1"` |

## theme.toml

```toml
id = "my-theme"      # same as the directory
name = "My theme"
version = "1.0.0"
api = "1.0"          # theme API version, see below
author = "You"
description = "Shown on the Themes page"

[settings.accent]
type = "color"       # text, textarea, color, select or checkbox
label = "Accent color"
default = "#0a6b55"  # checkbox defaults are "true" or "false"
```

Every setting is available as `theme.<name>`; checkbox values are the strings `"true"` and `"false"`. Colors are also CSS variables: `accent_dark` becomes `--accent-dark`. A `select` needs an `options` list.

## Theme API

The templates, variables and functions described here are theme API 1.1. Later 1.x versions only add to it, so a theme keeps working. Set `api` to the newest version whose features the theme uses: servers with an older API refuse to install it.

## Share a theme

```bash
cargo rustpress theme pack themes/my-theme
```

This creates `my-theme-1.0.0.zip`, which can be uploaded under **Admin > Themes** or published in the [marketplace](https://github.com/rustpress/marketplace). Installed packages are stored as `themes/<id>.zip` and take effect without a restart.
