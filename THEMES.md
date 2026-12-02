# Themes

A theme controls how public pages look. It contains templates, static files and settings, but no executable code: templates are rendered on the server, and pages are served with a policy that blocks all scripts.

The built-in theme is in [`core/themes/default`](core/themes/default) and is compiled into the server. To make your own, copy that folder to `themes/<id>/` next to the server, then choose it under **Admin > Settings > Appearance**. If a theme is missing or fails to render, the built-in theme is used and the error is logged.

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
| Category | `category-<slug>.html`, `category.html`, `index.html` |
| Post | `single-<category slug>.html`, `single.html`, `index.html` |
| Not found | `404.html`, `index.html` |

For example, `single-projects.html` gives posts in the "Projects" category their own layout.

| Variable | Contents |
|---|---|
| `site` | `title`, `description`, `url` (may be empty), `language` |
| `theme` | Values of the theme's settings |
| `page` | `kind`, `title`, `description`, `path`, `number`, `total`, `previous_url`, `next_url` |
| `posts` | Posts on this page of a list |
| `post` | The current post on a post page |
| `categories` | `name`, `slug`, `url`, `count`, most used first |
| `variables_url` | Stylesheet with the color settings |

A post has `id`, `title`, `url`, `excerpt`, `category`, `date`, `updated`, `reading_minutes` and, on its own page, `html` (already sanitized).

| Function | Purpose |
|---|---|
| `get_posts(category=, exclude=, limit=)` | Fetch posts, newest first |
| `asset("style.css")` | URL of an asset, with a version for caching |
| `value \| date("%Y-%m-%d")` | Format a date |

## Settings

```toml
name = "My theme"
version = "1.0.0"
description = "Shown on the Appearance page"

[settings.accent]
type = "color"       # text, textarea, color, select or checkbox
label = "Accent color"
default = "#0a6b55"  # checkbox defaults are "true" or "false"
```

Every setting is available as `theme.<name>`; checkbox values are the strings `"true"` and `"false"`. Colors are also CSS variables: `accent_dark` becomes `--accent-dark`. A `select` needs an `options` list.
