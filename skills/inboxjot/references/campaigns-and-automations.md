# Campaigns and Automations

Docs: https://inboxjot.com/docs/campaigns, https://inboxjot.com/docs/automations, https://inboxjot.com/docs/api-reference/create-campaign, https://inboxjot.com/docs/api-reference/send-campaign

Campaigns send one email to segments. Automations send a series of emails to each contact who meets a trigger. Both are marketing email: they go only to subscribed contacts, and they carry an unsubscribe link and one-click `List-Unsubscribe` headers.

## Before the First Send

- The from address is on a verified domain.
- The postal address is set in Settings, or on each sending domain.
- The audience has at least one subscribed contact.

## Campaigns

### Lifecycle

`draft` → `scheduled` → `sending` → `sent`. A campaign can also be `paused`, `failed` or `canceled`.

| Call (Full key)                                        | Effect                                                                                                                                  |
| ------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------- |
| `POST /v1/campaigns`                                   | Creates a draft. Nothing is sent.                                                                                                       |
| `GET /v1/campaigns`, `GET /v1/campaigns/{campaign_id}` | List (filter `query`, `status`; sort `sent`, `name`) and read.                                                                          |
| `PATCH /v1/campaigns/{campaign_id}`                    | Changes a `draft` or `scheduled` campaign. Otherwise `409 conflict`. The change shows live to people who have it open.                  |
| `POST /v1/campaigns/{campaign_id}/test`                | Sends to 1 to 5 addresses in `to`, with `[Test]` before the subject. Counts toward the plan's emails.                                   |
| `POST /v1/campaigns/{campaign_id}/send`                | Sends now, or schedules with a future `scheduled_at`. Call again on a scheduled campaign to change the time or send now. Answers `202`. |
| `POST /v1/campaigns/{campaign_id}/cancel`              | Cancels a scheduled, sending, paused or failed campaign. Sent emails stay sent.                                                         |
| `DELETE /v1/campaigns/{campaign_id}`                   | Deletes a draft campaign, or a canceled one that sent no emails.                                                                        |

Create and update fields:

| Field                                        | Rules                                                                                                            |
| -------------------------------------------- | ---------------------------------------------------------------------------------------------------------------- |
| `name`                                       | 1 to 200 characters.                                                                                             |
| `from`                                       | Up to 320 characters. Must be on a verified domain before you send.                                              |
| `reply_to`                                   | `null` clears.                                                                                                   |
| `subject`                                    | Up to 998 characters.                                                                                            |
| `preheader`                                  | Up to 500 characters.                                                                                            |
| `html`                                       | Inboxjot turns it into editor content, or sends it as written with `editor: "html"`. `html` wins over `content`. |
| `template_id`                                | Start from a template. `null` unlinks.                                                                           |
| `include_segment_ids`, `exclude_segment_ids` | Up to 50 each.                                                                                                   |
| `topic_id`                                   | Only contacts subscribed to it get the campaign. Defaults to the default topic.                                  |

### Who Gets It

- Contacts in an included segment and not in an excluded segment.
- Only `subscribed` contacts that the topic allows.
- Suppressed addresses and paused contacts are skipped.

### Send Checks

Send Campaign takes an optional `gradual` object, `{ "first_day": 100, "growth": "1.5x" }`, to spread the campaign over several days. `first_day` is 25, 50, 100, 250 or 500, and `growth` is `fixed`, `1.25x`, `1.5x`, `1.75x` or `2x`. Day 1 starts at `scheduled_at`, or now, and the last day sends the rest. After 7 days with no sends the plan steps back one day, and after 30 days it starts again from day 1. Send Campaign checks the from domain, the subject, the content, the postal address and the audience. A failure answers `400 validation_error`. A scheduled campaign checks again when it starts, and goes back to draft if a check fails.

### Footer

Inboxjot adds your postal address and an unsubscribe link to the footer when the content does not show them. To place them yourself, use `{{mailing_address}}` and link to `{{unsubscribe_url}}`.

### Pauses

| Reason              | Resumes                                               |
| ------------------- | ----------------------------------------------------- |
| Daily limit         | On its own after midnight UTC.                        |
| Gradual send        | On its own when the next day starts.                  |
| Bounce rate         | When you resume it. The limit is 3%.                  |
| Complaint rate      | When you resume it. The limit is 0.07%.               |
| Sending paused      | When you resume it after workspace sending is active. |
| Domain not verified | When you resume it after the domain is verified.      |

`paused_reason` on the campaign says why.

## Automations

Build automations in the dashboard, or with the API or MCP. Your code feeds them through contacts, topics, segments and `POST /v1/events`.

| Call (Full key)                               | Effect                                                                                                          |
| --------------------------------------------- | --------------------------------------------------------------------------------------------------------------- |
| `GET /v1/automations`                         | Lists automations with their trigger, status and counts.                                                        |
| `POST /v1/automations`                        | Creates an automation as a draft: `name`, `trigger`, `steps`, `first_step_id`, `exit`, `allow_reentry`.         |
| `GET /v1/automations/{automation_id}`         | Reads one automation with its steps, exit rules, counts, problems and `etag`.                                   |
| `PATCH /v1/automations/{automation_id}`       | Changes only the fields you send. `steps` replaces every step.                                                  |
| `DELETE /v1/automations/{automation_id}`      | Deletes the automation and its runs. Turn it off first.                                                         |
| `POST /v1/automations/{automation_id}/status` | `status`: `on` or `off`. Turning on fails with `400 validation_error` when the trigger or a step is incomplete. |

The MCP tools are `list_automations`, `get_automation`, `create_automation`, `update_automation`, `delete_automation` and `set_automation_status`. Automation status is `draft`, `on` or `off`. An automation starts runs only while it is on.

### Create and Update

```json
{
  "name": "Welcome series",
  "trigger": { "type": "event", "event": "user.created" },
  "first_step_id": "s1",
  "steps": {
    "s1": {
      "id": "s1",
      "type": "send_email",
      "template_id": "tpl_123",
      "from": "",
      "subject": "",
      "next": "s2"
    },
    "s2": {
      "id": "s2",
      "type": "wait",
      "amount": 2,
      "unit": "days",
      "next": null
    }
  }
}
```

- `steps` maps each step id to its step. The `id` of a step is the same as its key, and `next` names the step after it, or `null` to end the run.
- An empty `from` or `subject` uses the one of the template.
- Steps that do not connect return `400 validation_error`, and `errors` lists every problem with its location, such as `steps.s1.next`.
- `problems` in the response lists what to fix before the automation can turn on.
- To edit steps, read the automation, change its steps and send them all back. Send the `etag` you read in `If-Match`, so the update fails with `412 precondition_failed` when someone changed the automation in between.
- Keep the ids of the steps that stay. When an update removes a step where contacts wait, it fails with `409 contacts_waiting`. Send `exit_waiting_contacts: true` to let those contacts leave.

### Triggers

| Trigger (`type`)                         | Starts a run when                                                                                                           |
| ---------------------------------------- | --------------------------------------------------------------------------------------------------------------------------- |
| Event Received (`event`)                 | Your app sends the event with `POST /v1/events`. Optional `conditions` on `data.<path>` fields filter the event properties. |
| Subscribed to Topic (`topic_subscribed`) | A contact subscribes to the topic.                                                                                          |
| Added to Segment (`segment_added`)       | A contact is added to a static segment.                                                                                     |
| Matches Segment (`segment_matched`)      | A contact starts to match a dynamic segment. Checked every hour.                                                            |

### Steps

| Step (`type`)                           | Does                                                                                                                                                                                                                                                                                                                        |
| --------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Send Email (`send_email`)               | Sends a template. The from and subject can change.                                                                                                                                                                                                                                                                          |
| Wait (`wait`)                           | 1 to 365 minutes, hours or days.                                                                                                                                                                                                                                                                                            |
| Wait for Event (`wait_for_event`)       | Waits for up to 10 events, each on its own path. The first event to arrive and match its conditions wins. The Time Limit is 1 to 365 minutes, hours or days. When time runs out, a contact takes the Timed Out path (`on_timeout: "branch"`). With one event, the contact can instead continue on that path (`"continue"`). |
| Check If (`check_if`)                   | Up to 10 paths with conditions, checked from top to bottom. The contact takes the first path they match, or the Otherwise path (`no`). With one path, it reads as Yes and No.                                                                                                                                               |
| Update Contact Field (`update_contact`) | Sets or clears `first_name`, `last_name` or a contact property. The value can use merge tags such as `{{event.plan}}`.                                                                                                                                                                                                      |
| Subscribe to Topic (`update_topic`)     | Subscribes the contact to a topic, or unsubscribes them. A contact who unsubscribed from the topic or from all email stays unsubscribed.                                                                                                                                                                                    |
| Add to Segment (`update_segment`)       | Adds the contact to a static segment, or removes them.                                                                                                                                                                                                                                                                      |
| Track Event (`track_event`)             | Records an event for the contact, with up to 20 event properties. Other automations can start from it.                                                                                                                                                                                                                      |

- Up to 100 steps.
- Condition rules in Check If can use contact fields, `segment`, `topic`, `event.<name>` for past events (also `happened` and `not_happened`), `data.<path>` for the event properties of the trigger, and `step.<id>` with `opened`, `not_opened`, `clicked` or `not_clicked` for an email this automation sent.
- Turn the automation off to change the trigger, steps or exit rules. Runs pause while it is off and continue when it is on again.

### Exit Rules

- Exit events: up to 5 events. A run ends as soon as one arrives and matches its conditions.
- Exit conditions: a run ends before its next step when the contact matches. Rules use contact fields, `segment`, `topic` and `step.<id>` with `opened` or `clicked`.

A run that ends early has the status Exited. Its `exit_reason` says why:

| `exit_reason`     | Meaning                                   |
| ----------------- | ----------------------------------------- |
| `unsubscribed`    | The contact unsubscribed.                 |
| `suppressed`      | The address is on the suppression list.   |
| `removed`         | Someone removed the contact from the run. |
| `contact_deleted` | The contact was deleted.                  |
| `contact_erased`  | The contact was erased.                   |
| `step_deleted`    | The step the run was on was deleted.      |
| `exit_event`      | An exit event arrived.                    |
| `exit_condition`  | The exit conditions matched.              |

Run status is `active` (In Progress), `completed`, `exited` or `failed`.

### Re-entry

- Once per contact (`allow_reentry: false`) is the default. A contact goes through the automation one time only.
- Can re-enter (`allow_reentry: true`) lets a contact start again after their run ends. With Matches Segment, a contact enters again only after they stop matching and then match again.

## Over MCP

`create_campaign` makes a draft only. `send_test_campaign` sends a test to up to 5 addresses. `send_campaign` sends or schedules it. Call it only after the user confirms the audience, content and time. See [mcp.md](mcp.md) for editing live content.
