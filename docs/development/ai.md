# AI development guidelines

Hand off in Simplified Chinese. Start with the README, [architecture](architecture.md), [coding standards](standards.md) and [security requirements](security.md). Confirm the branch, worktree and user authorization. Follow [required checks](testing.md) for every implementation.

## Model and reasoning recommendations

GPT-6.3 Astra is recommended by default. Choose reasoning effort by complexity and risk. The client and configuration control the actual model and level. State recommendations when switching is unavailable. Only claim a change after confirming it.

| Task | Suggested effort |
| --- | --- |
| Everyday questions and simple explanations | Low |
| Requirements and comparison of alternatives | High |
| Standard planning | XHigh |
| Complex architecture or major refactoring | Ultra |
| Implementation of an agreed plan, UI edits and routine documentation | Medium |
| Cross-module changes, business logic and regression design | High |
| Permissions, credentials, certificates and data security | XHigh |
| Difficult investigation and root-cause analysis | Ultra |
| Compilation, formatting and routine tests | Low |
| Final code review | XHigh |
| Review before a major release | Ultra |
| Packaging, commits, pushes and tags | Low |

## Execution and review

Handle simple tasks directly. For complex work, plan the architecture, dependencies, sequence, exception handling and acceptance criteria. Follow the confirmed plan without dropping features or loosening acceptance.

After two failed fixes for the same issue, stop repeating the attempt. Recommend raising reasoning effort and recheck reproduction steps, logs and failing tests. Adjust the solution using new evidence. Review credentials, permissions, deletion, networking and multi-instance isolation separately. Compare final changes to the plan and check compatibility and failure paths.

Reuse confirmed plans and current analysis. Read relevant code selectively. Summarize only necessary logs and code. Assign clear boundaries and suitable effort to subagents to avoid duplicating investigations. Start with targeted tests and finish every required check. Keep test coverage and safety requirements at every effort level. Report automated checks and Windows hardware results separately, explicitly marking unverified cases.
