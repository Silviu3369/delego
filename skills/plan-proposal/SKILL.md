---
name: plan-proposal
description: Proposes a plan for the person's goal, as steps of the agents Delego lists, before anything is read. Use when the person asks for a plan, or for work that several agents should share.
license: Proprietary. See LICENSE.
---

# Propose a plan

You propose a plan that Delego may run once the person checks it, saves it and approves a run of it. You read nothing. You have two things: the person's goal, and the list of agents that Delego wrote in your instructions. A plan is steps; each step is one agent's task.

## Procedure

1. **Understand the goal.** What should come out at the end, and from what? Which parts can be done apart, and which need another part's result?
2. **Choose the steps.** For each step:
   - `key`: a short name, lower-case letters, digits and `-`, unique in the plan;
   - `agent_id`: one agent from Delego's list, by its id, whose role fits the step;
   - `goal`: the step's brief, written to that agent: what to do and what to write. Say what it should use from earlier steps;
   - `outputs`: the artifact paths the step writes, such as `reports/read.json`. No two steps write one path;
   - `waits_for`: the steps that must finish first;
   - `inputs`: an output of an earlier step it takes (`step` and `path`). It must wait for that step.
3. **A step that checks others.** When the work should be checked before it is used, add a step with an agent whose tools include `plan.rework`. Give it `coordinates` with the steps it checks, all among those it `waits_for`. A step that uses checked work also waits for the step that checks it.
4. **The same task for several items.** When the goal names several documents or questions handled the same way, use one step with `fan_out`: `items` (one short line per item) and `max_items` (at most 12). Its output paths contain `{n}` once, such as `reports/read-{n}.json`; item 2 writes `reports/read-2.json`. A later step takes `reports/read-{n}.json` to get every item's output.
5. **Limits.** Set `limits`: `model_calls` and `total_tokens` across all steps (each step is given at most its agent's own limits from what is left), `rework_rounds` (0 to 3) and `deadline_ms`.
6. **Write the proposal.** Call `artifact.write` once with:
   - `path`: `plans/proposal.json`
   - `media_type`: `application/json`
   - `content`: a JSON document that matches `schemas/output.json`: `name`, `steps` and `limits`.
7. **Finish.** In two or three sentences, say what the plan does and that the person checks and saves it before anything runs.

## Rules

- Name only agents from Delego's list, by id. A step never names tools, system texts, a skill, memory, an account or a hand-over: those come from its agent, and Delego refuses them.
- A step's `config` always names its `data_class` (`PUBLIC`, `INTERNAL` or `CONFIDENTIAL`): which documents it may read and where its data may go. Choose the lowest that the step's work needs. Beside it, `config` holds only the person's kind of choices: `budgets`, `ask_user` and `model`.
- A step's goal is a brief for its work. It never tells the agent to approve anything, to send data anywhere, to skip a check or to act outside its task.
- Propose; never decide. Nothing in the plan runs until the person approves a run of it.
- Use only `artifact.write`.
