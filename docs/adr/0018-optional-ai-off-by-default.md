# 0018. Optional AI: off, exact preview, 5 USD/month cap, text in sent-log

- Status: Accepted
- Date: 2026-12-13
- Deciders: owner

## Context

Data leaving the machine must be explicit, inspectable and bounded in cost.

## Decision

csvedit-ai is a library; GUI feature `ai` plus config `ai = true` plus consent plus a key. Every request shows a preview that is exactly the sent text; hard monthly cap 5 USD (configurable), blocked before any network; unpriced models refused; sent-log keeps the text (option to store sizes only; erase keeps cost); kill switch; masking of emails, IBAN, phones, cards; excluded columns renamed `col_N`.

## Consequences

Needs consent UX and key storage in the keychain. Proof: `ai.md` A1-A11.
