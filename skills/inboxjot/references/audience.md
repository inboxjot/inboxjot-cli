# Contacts, Segments, Topics and Events

Docs: https://inboxjot.com/docs/contacts, https://inboxjot.com/docs/segments, https://inboxjot.com/docs/topics, https://inboxjot.com/docs/track-events

Contacts are the people who get marketing email: campaigns and automations. Transactional email through the API does not need a contact. Every route here needs a **Full** key. A key limited to one domain answers `403`.

## Contacts

### Create or Update

`POST /v1/contacts` creates the contact, or updates the contact with the same address. It answers `201` for a new contact and `200` for an existing one. The response has `created: true` for a new contact.

| Field                     | Rules                                                                                                                                                                                 |
| ------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `email`                   | Required. Up to 320 characters. Invalid and disposable addresses are refused.                                                                                                         |
| `first_name`, `last_name` | Up to 200 characters. `null` clears.                                                                                                                                                  |
| `language`                | A code such as `en` or `pt-BR`.                                                                                                                                                       |
| `notes`                   | Up to 5,000 characters. `null` clears.                                                                                                                                                |
| `properties`              | Values keyed by property key. Each value matches its type: text up to 2,000 characters, number, boolean, date, or a choice option. `null` clears one. Values merge with the old ones. |
| `subscribed`              | A new contact is subscribed. `false` unsubscribes from all email. Leave it out to keep an existing contact's status.                                                                  |
| `segment_ids`             | Up to 50 static segments to add. Each must exist.                                                                                                                                     |

### Read, Update, Delete

`GET`, `PATCH` and `DELETE /v1/contacts/{contact_id}` take the contact id **or** the email address.

- `GET` returns the contact with its segments, every topic and every brand with the contact's choice.
- `PATCH` updates only the fields you send. It also takes `topics`: up to 100 `{ "id", "status" }` with `subscribed` or `unsubscribed`, and `brands`: up to 20 in the same shape. Unsubscribing from a brand stops every topic of that brand.
- `PATCH` with `segment_ids` **replaces** the static segments. The contact leaves the ones not in the list.
- `DELETE` removes the contact. For a privacy request, use `POST /v1/contacts/erase` with the `email`: Inboxjot also deletes their emails, events and logs in the workspace, and keeps the address on the suppression list.

### List

`GET /v1/contacts`, newest first, with an exact `total`. Filters: `query` (address or name, up to 200 characters), `status`, `segment_id`. Sort: `added`, `contact`, `last_activity`.

### Statuses

| Status           | Meaning                                                       |
| ---------------- | ------------------------------------------------------------- |
| `subscribed`     | Gets campaigns and automation email.                          |
| `pending`        | Waits for double opt-in confirmation. Shown as Not Confirmed. |
| `not_subscribed` | Gave no consent, so gets no marketing email.                  |
| `unsubscribed`   | Opted out, so gets no marketing email.                        |

Bounces and complaints add the address to the suppression list. A complaint and some bounces also unsubscribe the contact. `is_suppressed` shows it in the list.

### Properties

Define custom properties in the dashboard (Contacts › Properties) before you send them. Types: Text, Number, Date, True or false, Choice. A key starts with a letter and uses lowercase letters, numbers and underscores. The key cannot change. The MCP tool `list_contact_properties` lists them.

### CSV Import

Dashboard or API. Up to 100 MB. One column must be the email. To subscribe the contacts to a topic, you confirm they gave consent. Without a topic, new contacts are saved as `not_subscribed`.

## Segments

A segment is a group of contacts. Campaigns send to segments. The type cannot change after creation.

| Type      | Members                                                                                       |
| --------- | --------------------------------------------------------------------------------------------- |
| `static`  | The contacts you add: by hand, by CSV import, with `segment_ids`, or with the members routes. |
| `dynamic` | Every contact that matches its conditions. It updates as contacts change.                     |

| Call                                                | Use                                                                                                         |
| --------------------------------------------------- | ----------------------------------------------------------------------------------------------------------- |
| `POST /v1/segments`                                 | `name` (1 to 100), `type`, optional `description` (up to 500), and `conditions` for a dynamic segment only. |
| `GET /v1/segments`, `GET /v1/segments/{segment_id}` | List (filter by `type`, `query`) and read.                                                                  |
| `PATCH /v1/segments/{segment_id}`                   | New `conditions` replace the old ones.                                                                      |
| `DELETE /v1/segments/{segment_id}`                  | The contacts stay. Fails while an unsent campaign, another segment or an automation uses it.                |
| `GET /v1/segments/{segment_id}/members`             | Static only. For a dynamic segment, use `GET /v1/contacts?segment_id=…`.                                    |
| `POST` / `DELETE /v1/segments/{segment_id}/members` | `contact_ids`, 1 to 1,000. Static only.                                                                     |

Conditions:

```json
{
  "match": "all",
  "rules": [
    { "field": "property.plan", "operator": "is", "value": "pro" },
    {
      "match": "any",
      "rules": [
        { "field": "email.opened", "operator": "within", "value": "30d" },
        {
          "field": "event.order.completed",
          "operator": "at_least",
          "value": { "count": 2, "days": 30 },
          "filter": {
            "match": "all",
            "rules": [
              {
                "field": "data.total",
                "operator": "greater_than_or_equal",
                "value": 50
              }
            ]
          }
        }
      ]
    }
  ]
}
```

- `match`: `all` or `any`. A rule can be a group with its own `match` and `rules`. Groups go one level deep.
- Up to 20 rules in all. The rules in event filters count too.
- Fields: `email`, `first_name`, `last_name`, `language`, `status`, `created_at`, `segment`, `email.sent`, `email.delivered`, `email.opened`, `email.clicked`, `email.bounced`, `email.complained`, `property.<key>`, `event.<name>`.
- Text operators: `is`, `is_not`, `contains`, `not_contains`, `starts_with`, `ends_with`, `is_set`, `is_not_set`.
- Number operators: `equals`, `not_equals`, `greater_than`, `greater_than_or_equal`, `less_than`, `less_than_or_equal`, `between`, `is_set`, `is_not_set`. `between` takes `[low, high]`.
- Date operators: `within`, `not_within`, `before`, `after`, `is_set`, `is_not_set`. A window is a date or a number of days, such as `30d`.
- `status` and choice properties: `is`, `is_not`. Choice properties also take `is_set` and `is_not_set`.
- `segment`: `in`, `not_in`, with a static segment id.
- Email activity and `event.<name>`: `within`, `not_within`, `at_least`, `never`. `at_least` takes `{ "count": 2, "days": 30 }`, count up to 1,000, up to 400 days.
- An `event.<name>` rule can take a `filter`: conditions on the event properties. Filter rules use `data.<path>` fields, such as `data.plan` or `data.order.total`, with the text, number and date operators.

## Topics

A topic is a kind of email a contact can choose, such as product news. Every campaign sends on one topic. Each workspace starts with a default Marketing topic. A workspace can have up to 100 topics (`403 limit_exceeded` after that).

A contact gets a topic when their topic status is `subscribed`, or when they have no status and the topic is on by default.

| Field (`POST /v1/topics`, `PATCH /v1/topics/{topic_id}`) | Rules                                                                      |
| -------------------------------------------------------- | -------------------------------------------------------------------------- |
| `name`                                                   | 1 to 100 characters. Required on create.                                   |
| `description`                                            | Up to 500 characters. Shown on the preference page.                        |
| `default_subscribed`                                     | New contacts get the topic until they choose.                              |
| `visibility`                                             | `public` shows it on the preference page. `private` hides it.              |
| `double_opt_in`                                          | A form sign-up must confirm by email first.                                |
| `form_enabled`                                           | Turns on the hosted sign-up form. Needs a sender first.                    |
| `sender_name`, `sender_email`                            | From for confirmation emails. `sender_email` is on a verified domain.      |
| `redirect_url`                                           | An `https://` page after sign-up.                                          |
| `brand_id`                                               | The brand that owns the topic. Defaults to the default brand. Create only. |

- `DELETE /v1/topics/{topic_id}` moves its sent campaigns to the default topic. The default topic cannot be deleted, and neither can a topic that an unsent campaign uses.
- **The API cannot subscribe a contact to a topic they unsubscribed from.** Only the contact can, on the preference page or through a new confirmation link. It can reverse an unsubscribe that the team made.

## Brands

A brand is a name readers see on the unsubscribe page, with its own logo and topics. Each workspace starts with a default brand. The plan sets how many brands a workspace can have: 1 on Hobby, 3 on Starter and 5 on Pro. A contact who leaves one brand stays subscribed to the others.

- `GET /v1/brands` lists brands, oldest first. `POST /v1/brands` and `PATCH /v1/brands/{brand_id}` take `name` (1 to 100 characters).
- `DELETE /v1/brands/{brand_id}` fails for the default brand and for a brand that still has topics.
- Add a logo in the dashboard. The API does not upload logos.
- **The API cannot subscribe a contact to a brand they unsubscribed from.** Only the contact can.

### Sign-Up Form

A public topic with the form on accepts `POST /v1/forms/{topic_id}` with `email` and optional `first_name` and `last_name`. With double opt-in, the confirmation link works for 7 days.

```html
<form method="POST" action="https://api.inboxjot.com/v1/forms/<topic_id>">
  <input type="email" name="email" required />
  <button type="submit">Subscribe</button>
</form>
```

## Track Events

`POST /v1/events` tells Inboxjot a contact did something. It answers `202` with `contact_id`.

```json
{
  "event": "order.completed",
  "email": "riti@example.com",
  "user_id": "usr_8842",
  "properties": { "order_id": "4821", "total": 49 }
}
```

| Field         | Rules                                                                                                                                                                       |
| ------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `event`       | Required. The event name, 1 to 100 characters. Starts with a letter or number, then letters, numbers, `.`, `_`, `:` or `-`.                                                 |
| `email`       | The contact address. A new address creates a **subscribed** contact. Disposable addresses are refused.                                                                      |
| `user_id`     | Your id for the contact, 1 to 255 characters. With an `email`, it is saved on the contact. Without one, a contact must already have it, or the call answers `404`.          |
| `properties`  | Optional event properties, a JSON object up to 16 KB.                                                                                                                       |
| `id`          | Optional. Your id for the event, 1 to 64 letters, numbers, `-` or `_`. Inboxjot records an id once for 24 hours, so a retry with the same id is safe.                       |
| `occurred_at` | Optional. ISO 8601 with an offset, within the last 400 days and not in the future. Leave it out for now. An event older than 72 hours is recorded but starts no automation. |

- Send `email`, `user_id` or both. At least one is required.
- An `email` and a `user_id` that belong to different contacts answer `409 conflict`.
- `POST /v1/events/batch` takes an array of 1 to 100 events and answers `202` with `{ "data": [{ "contact_id" }, …] }`. A batch is all or nothing: one invalid event refuses the whole batch. The error message names the event, such as "Event 2".
- Automations with an Event Received trigger for this event start a run.
- Runs that wait for this event continue.
- Emails in an automation started by the event can use `{{event.<field>}}`, also for nested properties such as `{{event.order.total}}`, up to 5 levels deep. The properties of an event that resumes a Wait for Event step are not added.

## MCP Tools

`list_contacts`, `get_contact`, `create_contact`, `update_contact`, `set_contact_topics`, `set_contact_brands`, `delete_contact`, `list_segments`, `list_topics`, `list_contact_properties`, `list_brands`, `get_brand`, `create_brand`, `update_brand`, `delete_brand`, `create_segment`, `create_topic`, `track_event`.
