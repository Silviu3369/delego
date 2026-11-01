# Delego

*Delego* (Latin: "I delegate"). A local-first Windows desktop platform where AI agents do work under the authority you grant — with the model you choose, hosted or local — and every consequential action leaves a durable, verifiable record.

Delego depends on no single model vendor and no single AI coding tool (ADR-027). Any provider that speaks one of its protocol families can be used, including only a local model, and the repository's instructions for AI assistants are tool-neutral (`AGENTS.md`).

**Status:** architecture baseline v0.3.1 (1 November 2026). Implementation starts at milestone M0.

## Documents

| File | Contents |
| --- | --- |
| `AGENTS.md` | Instructions for any AI coding assistant (the only source) |
| `CLAUDE.md` | One-line pointer to `AGENTS.md` for Claude Code |
| `docs/architecture.md` | Canonical architecture |
| `docs/security.md` | Threat model, policy, named pipes, data residency |
| `docs/model-gateway.md` | Any-model design: protocol families, local models, qualification |
| `docs/decisions.md` | Architecture Decision Records |
| `docs/quality-gates.md` | Pass/fail gates per milestone |
| `docs/milestones/` | Task lists: M0, M1 detailed; M2 outline |
| `docs/ideas.md` | Proposals not yet accepted |
| `docs/dependencies.md` | Every dependency with purpose and licence |
| `docs/sources.md` | Sources checked and when, and facts still to verify |
| `config/providers.example.toml` | Example model provider configuration |

## Stack

Rust (Tokio) · Tauri 2 + React/TypeScript · SQLite (WAL) · Windows named pipes · provider-neutral model gateway over three wire-protocol families (Messages-style, Responses-style, Chat Completions-style), no vendor SDKs · Agent Skills-compatible skills · MCP via the official Rust SDK, behind Delego's own types.

## Build

Instructions are added in M0 (task T0.9).
