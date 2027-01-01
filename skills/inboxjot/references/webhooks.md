# Webhooks

Docs: https://inboxjot.com/docs/webhooks, https://inboxjot.com/docs/api-reference/event-types, https://inboxjot.com/docs/api-reference/verify-signatures, https://inboxjot.com/docs/api-reference/create-webhook

A webhook sends a `POST` to your server when something happens to an email, a contact, a campaign, a suppression or a domain. Use it instead of polling `GET /v1/emails/{email_id}`, which needs a Full key.

## Create an Endpoint

In the dashboard (Webhooks › Add Endpoint) or with the API (Full key):

```bash
curl -X POST https://api.inboxjot.com/v1/webhooks \
  -H "Authorization: Bearer $INBOXJOT_API_KEY" \
  -H "Content-Type: application/json" \
  -d '{
    "name": "Production",
    "url": "https://acme.dev/webhooks/inboxjot",
    "events": ["email.delivered", "email.bounced", "email.complained"]
  }'
```

| Field    | Rules                                                                             |
| -------- | --------------------------------------------------------------------------------- |
| `name`   | 1 to 100 characters.                                                              |
| `url`    | `https://` on a public address, up to 2,000 characters, no user name or password. |
| `events` | At least one event type. On update, the list replaces the old one.                |

If an endpoint has every event type selected, it also receives the event types that Inboxjot adds later.
| `status` | Update only: `enabled` or `disabled`. Send `enabled` to turn an endpoint back on. |

**The response holds the signing secret.** Store it as `INBOXJOT_WEBHOOK_SECRET`. Other webhook responses and the MCP tool `list_webhooks` do not include it.

Other calls: `GET /v1/webhooks`, `GET /v1/webhooks/{endpoint_id}` (with recent deliveries), `PATCH /v1/webhooks/{endpoint_id}`, `DELETE /v1/webhooks/{endpoint_id}`.

| Call                                     | Effect                                                                                  |
| ---------------------------------------- | --------------------------------------------------------------------------------------- |
| `GET /v1/webhooks/{endpoint_id}/secret`  | Returns the signing secret. The dashboard webhook page also shows it.                   |
| `POST /v1/webhooks/{endpoint_id}/secret` | Replaces the signing secret and returns the new one. The old one stops working at once. |

Create Webhook and the secret routes take no `Idempotency-Key`, because a stored response would keep the secret.

## Event Types

| Event                        | Sent when                                                                                                                                                                           |
| ---------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `email.sent`                 | Inboxjot handed the email to the mail server.                                                                                                                                       |
| `email.delivered`            | The receiving server accepted it.                                                                                                                                                   |
| `email.delivery_delayed`     | Delivery is delayed and still retrying.                                                                                                                                             |
| `email.opened`               | Opened. `actor`: `human`, `apple_mpp`, `scanner` or `unknown`.                                                                                                                      |
| `email.clicked`              | A link was clicked. `actor`: `human`, `scanner` or `unknown`. `link` when known.                                                                                                    |
| `email.bounced`              | Refused. `bounce.type`: `permanent`, `transient` or `undetermined`. `bounce.message` is the server reply. A permanent bounce suppresses the address.                                |
| `email.complained`           | Marked as spam. `complaint.type` is `abuse`.                                                                                                                                        |
| `email.rejected`             | The mail server refused to send it. `reason`.                                                                                                                                       |
| `email.failed`               | It cannot be sent. `reason`.                                                                                                                                                        |
| `email.suppressed`           | A recipient was skipped and the others got the email. One event per skipped address. `recipient`, and `reason`: `suppression_list` or `blocked_pattern`.                            |
| `email.unsubscribed`         | The recipient unsubscribed.                                                                                                                                                         |
| `contact.created`            | A contact was created.                                                                                                                                                              |
| `contact.updated`            | A contact changed.                                                                                                                                                                  |
| `contact.deleted`            | A contact was deleted. Data is the contact as it was.                                                                                                                               |
| `contact.subscribed`         | A contact can get marketing email from a brand again. One event per brand.                                                                                                          |
| `contact.unsubscribed`       | A contact stopped getting marketing email from a brand. One event per brand. An unsubscribe from all email sends one event for each brand that the contact was still subscribed to. |
| `contact.topic.subscribed`   | A contact joined a topic. One event per topic.                                                                                                                                      |
| `contact.topic.unsubscribed` | A contact left a topic. One event per topic.                                                                                                                                        |
| `campaign.sent`              | A campaign finished. Inboxjot sends it once.                                                                                                                                        |
| `suppression.created`        | An address went on the suppression list.                                                                                                                                            |
| `suppression.deleted`        | An address came off the suppression list.                                                                                                                                           |
| `domain.verified`            | A domain became verified.                                                                                                                                                           |
| `domain.failed`              | A domain failed verification.                                                                                                                                                       |
| `email.received`             | An inbox received a message. An inbox with a webhook sends it only to that webhook. See [inbound.md](inbound.md).                                                                   |
| `email.held`                 | A message was held as spam or a virus.                                                                                                                                              |

Email event data: `email_id`, `to`, `from`, `subject`, and `tags` when the email had tags. Contact event data: `contact_id`, `email`, `user_id`, `first_name`, `last_name`, `status`, `language`, `properties`, `brands` (each `{ "brand_id", "status" }`), `created_at`, `updated_at`. Subscription event data (`contact.subscribed`, `contact.unsubscribed`, `contact.topic.*`): `contact_id`, `email`, `user_id`, `brand_id` or `topic_id`, `source`, and and, if an email caused the change, the `email_id` and the `tags` of that email. `source`: `one_click` (the one-click unsubscribe button in the mail app), `preferences` (the unsubscribe link in an email, or the preferences page), `complaint`, `form`, `confirmation`, `dashboard`, `api` (a request with an API key, or a connected app such as the CLI), `mcp` (an AI tool that uses the Inboxjot MCP server), `import` or `automation`. Inboxjot also sends `contact.updated` for these changes, as before. Campaign event data: `campaign_id`, `name`, `topic_id`, `queued_count`, `skipped_count`, `started_at`, `completed_at`. Suppression event data: `suppression_id`, `email`, `reason` (`bounce`, `complaint` or `manual`), `scope` (`all` or `marketing`), `expires_at`, and, if an email caused the suppression, the `email_id` and the `tags` of that email. Domain event data: `domain_id`, `name`, `status`, `region`, `records` (each `kind`, `type`, `name`, `value`, `status`). Inbound event data: `message_id`, `inbox_id`, `thread_id`, `from`, `to`, `cc`, `recipient`, `subject`, `received_at`, `status`, `tags`, `attachments`, `authentication`, `spam`, `virus`. It has no body.

```json
{
  "id": "evt_…",
  "type": "email.delivered",
  "created_at": "2026-10-17T09:30:00.000Z",
  "data": {
    "email_id": "eml_…",
    "to": ["riti@example.com"],
    "from": "Acme <hello@send.acme.dev>",
    "subject": "Your receipt from Acme"
  }
}
```

## Payload Changes

Inboxjot does not put a version number on webhook payloads. A change only adds to a payload:

- An event type can get new fields at any time.
- An existing field keeps its name, its type and its meaning.
- New event types can come at any time. If an endpoint has every event selected, it receives them.
- If a field must change in a way that breaks your code, Inboxjot sends a new event type with a new name, such as `v2.contact.updated`.

Ignore the fields and the event types that your code does not know. Do not fail on them.

## Verify Signatures

Requests follow the Standard Webhooks spec.

| Header              | Value                                           |
| ------------------- | ----------------------------------------------- |
| `webhook-id`        | The event id, the same as `id` in the body.     |
| `webhook-timestamp` | Unix time in seconds.                           |
| `webhook-signature` | One or more `v1,<base64>`, separated by spaces. |

1. Read the **raw** body. Do not parse and re-encode it.
2. Remove the `whsec_` prefix from the secret and base64-decode the rest.
3. Compute HMAC-SHA256 over `{webhook-id}.{webhook-timestamp}.{body}` with that key. Base64-encode the result.
4. Accept when one signature in the header matches. Use a constant-time compare.
5. Refuse a timestamp more than 5 minutes old.

The SDKs do this: `verifyWebhook({ payload, headers, secret })` in Node.js, `verify_webhook(payload=…, headers=…, secret=…)` in Python, `webhooks::verify(&secret, &headers, &body)` in Rust, `webhook.Verify(payload, r.Header, secret)` in Go.

```javascript
import { verifyWebhook } from 'inboxjot';

export async function POST(request) {
  const event = await verifyWebhook({
    payload: await request.text(),
    headers: request.headers,
    secret: process.env.INBOXJOT_WEBHOOK_SECRET,
  });
  await queue.add(event.id, event);
  return new Response(null, { status: 204 });
}
```

## Delivery and Retries

- Answer `2xx` within 10 seconds. Queue slow work.
- A failed delivery retries 5 times: after 1 minute, 10 minutes, 1 hour, 6 hours and 16 hours.
- The `webhook-id` stays the same across retries. Store it and skip ids you already handled.
- If the last retry fails and the endpoint had no successful delivery in the last 24 hours, Inboxjot turns the endpoint off. Turn it on with `PATCH` and `status: "enabled"`.
- The dashboard Event Log lists every delivery. Replay Event sends one again. Send Test Event checks your setup.
