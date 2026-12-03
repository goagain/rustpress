# Publishing with the API

Scripts and other apps can publish on your site with a token. A token acts for the administrator who created it, but only within its permissions. It can never change settings, users, plugins or themes.

| Permission | Allows |
|---|---|
| `posts:write` | Publish posts and other entries, edit existing ones, list content types |
| `posts:delete` | Delete entries |
| `media:write` | Upload images |

Create and revoke tokens under **Admin > Settings > API access**. The server stores only a hash, so a token is shown once. Tokens stop working when their user is banned or deleted.

## Publish a post

Create an access token, then:

```bash
curl https://example.com/api/posts \
  -H "Authorization: Bearer $RUSTPRESS_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"title": "Hello", "content": "Written in **Markdown**.", "category": "Notes"}'
```

The answer contains the `id` of the entry. It is public immediately, at `/posts/<id>`.

| Request | Purpose |
|---|---|
| `POST /api/posts` | Publish an entry. Needs `title` and `content`; `description`, `category`, `content_type` and `fields` are optional |
| `PUT /api/posts/<id>` | Change an entry. Values that are not sent stay the same. `"create_version": true` keeps the old version |
| `DELETE /api/posts/<id>` | Delete an entry |
| `GET /api/posts`, `GET /api/posts/<id>` | Read entries, without a token |
| `GET /api/content-types` | Content types and their fields |
| `POST /api/upload/image` | Upload a PNG, JPEG, GIF, WebP or AVIF as the form field `image`. The answer contains its `url` |

To publish something other than a blog post, set its type and fields:

```json
{
  "title": "RustPress",
  "content": "A content management system.",
  "content_type": "project",
  "fields": { "repository": "https://github.com/goagain/rustpress", "technologies": ["Rust"] }
}
```

Errors have a `message`. The status is 401 if the token is not valid, 403 if it lacks a permission, and 422 if a plugin rejected the entry.

## Connect an app with OAuth

Apps that other people use should not ask for a token. They can use OAuth 2.0 with the authorization code flow and PKCE, which most OAuth libraries support. There is no client secret.

1. The site owner registers the app under **Admin > Settings > API access** and gets a client ID. Redirect addresses must use HTTPS. Programs on the user's computer can use `http://127.0.0.1`, where the port may differ from the registered one.
2. The app opens this address in the browser:

   ```text
   https://example.com/oauth/authorize
     ?response_type=code
     &client_id=<client ID>
     &redirect_uri=<registered address>
     &scope=posts:write media:write
     &state=<random value>
     &code_challenge=<challenge>
     &code_challenge_method=S256
   ```

3. An administrator signs in and approves the request. The browser returns to the redirect address with `code` and `state`, or with `error=access_denied`. The app must check that `state` is the value it sent.
4. Within five minutes, the app exchanges the code. It works once.

   ```bash
   curl https://example.com/oauth/token \
     -d grant_type=authorization_code \
     -d client_id=<client ID> \
     -d redirect_uri=<the same address> \
     -d code=<code> \
     -d code_verifier=<verifier>
   ```

The answer contains an `access_token` that is valid for 90 days. There are no refresh tokens: when it expires, the app asks again. To disconnect, the app sends the token to `/oauth/revoke` as the form field `token`.
