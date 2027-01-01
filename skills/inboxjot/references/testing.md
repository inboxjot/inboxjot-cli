# Test Mode and Test Addresses

Docs: https://inboxjot.com/docs/test-mode and https://inboxjot.com/docs/test-addresses

## Test Mode

A workspace without a plan is in test mode.

- It sends only to its members' account emails and to test addresses, 100 recipients a day. Anything else answers `403 test_mode`.
- It cannot send campaigns, turn on automations or receive mail.
- Choosing a plan in Settings › Billing ends it at once. API keys keep working.

## Test Addresses

`delivered@inboxjot.dev`, `bounced@inboxjot.dev` and `complained@inboxjot.dev` simulate that result with real webhook events. No mail leaves Inboxjot.

- Add a label after `+`, such as `bounced+signup@inboxjot.dev`.
- Never mix test and real addresses in one email. It answers `400 validation_error`.
- Tests count toward the sending limits, but not in statistics or suppressions.
