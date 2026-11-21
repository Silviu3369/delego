# Examples

Material to import into Delego by hand. Nothing here is loaded by Delego on its own.

## `skills/docs-answer` (M5 T5.12)

A skill that answers a question about a public product or service from a remote documentation server, with a short report in which every claim cites the address of a page the server returned in that run.

It expects the Microsoft Learn MCP Server (`https://learn.microsoft.com/api/mcp`; no account, no charge; using it means agreeing to the Microsoft Learn Terms of Use):

1. **Connections → Tool servers → Add a tool server:** name `learn`, address `https://learn.microsoft.com/api/mcp`, confirmed in the Windows confirmation. The skill names its tools `mcp.learn.<tool>`, so the name must be `learn`.
2. **Review** `microsoft_docs_search` as "Reads only (R1)", confirmed in the Windows confirmation. Its results are passages of pages with their addresses, enough to answer and cite; the skill reads no whole page (`microsoft_docs_fetch`), which keeps a task small. The other tools are not used.
3. **Agents → Skills:** import this folder, then enable it.
4. An agent with this skill, for example through `ctl agent add docs-helper --skill example/docs-answer`, given a task whose data is `PUBLIC`.

Every search leaves the computer, so the first one in a task asks for your approval; its card can also allow any question to this server for 7, 30 or 90 days, only in tasks that hold `PUBLIC` data (`docs/security.md` §5.1).

`ctl run check <run>` (or the task page's check) passes only if every address the report cites came back in that run's tool answers, exactly as written there (`crates/delego-skills/src/evals.rs`).
