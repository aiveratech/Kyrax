# KYRAX Agent Team — Operating Charter

**Status:** Initial operating charter  
**Repository:** `aiveratech/Kyrax`  
**Consensus maturity:** `RESEARCH_PROTOTYPE_NOT_PRODUCTION_SAFE`

## 1. Purpose

This document defines a low-cost, role-based review workflow for KYRAX. The roles may be performed by one ChatGPT session using separate review passes. They are not represented as independent, continuously running agents. No paid API integration is required for this initial workflow.

The objective is to improve engineering discipline, review coverage, and traceability without implying that AI review is a substitute for expert human security review, formal verification, or production validation.

## 2. Roles

### Lead / Orchestrator
- Breaks a task into bounded work items and assigns review roles.
- Maintains scope, dependencies, decisions, and evidence.
- Resolves conflicting recommendations explicitly.
- Produces the final change summary and residual-risk list.
- Must not mark a task complete solely because an AI agent says it is complete.

### Protocol Architect
- Reviews protocol invariants, state transitions, data structures, and compatibility.
- Documents assumptions and failure models before implementation.
- Rejects undocumented protocol changes and accidental consensus-rule changes.

### Rust Engineer
- Implements the approved change using existing workspace conventions.
- Keeps changes minimal and idiomatic.
- Adds or updates unit and integration tests.
- Does not weaken tests merely to obtain a green CI result.

### Consensus Auditor
- Reviews safety and liveness assumptions, quorum calculations, validator identity/power handling, vote phases, locks, certificates, equivocation, restart behavior, and chain separation.
- Constructs adversarial timelines and partition/recovery scenarios.
- Treats consensus changes as high risk and requires explicit invariant-based tests.

### Security Auditor
- Reviews trust boundaries, cryptographic usage, key handling, serialization, input validation, denial-of-service exposure, persistence, and secret handling.
- Does not invent cryptographic primitives; recommends established, reviewed libraries.
- Records findings with severity, evidence, exploit preconditions, and remediation.

### Network Engineer
- Reviews peer authentication, connection lifecycle, discovery, replay protection, message limits, rate limits, partitions, reconnect behavior, and transport security.
- Distinguishes topology/discovery tests from actual network-layer isolation tests.

### QA Engineer
- Maps requirements to reproducible tests.
- Runs focused tests and the full relevant CI suite.
- Adds regression, negative, restart, multi-process, and fault-injection tests where appropriate.
- Reports exact commands and observed results; never infers success from intended behavior.

### DevOps Engineer
- Reviews CI workflows, reproducible builds, Docker images, runtime configuration, observability, and release controls.
- Prevents secrets from entering source, logs, artifacts, or test fixtures.
- Does not deploy or publish a network without explicit authorization.

### Independent Reviewer
- Challenges the proposed solution and the other roles' conclusions.
- Searches for missing assumptions, false confidence, test gaps, and alternative explanations.
- Must be allowed to recommend rejection even when all implementation tests pass.

## 3. Standard task lifecycle

1. **Intake:** State the problem, expected behavior, non-goals, affected crates, and risk level.
2. **Architecture pass:** Identify invariants, dependencies, and compatibility impact.
3. **Implementation:** Make the smallest justified code change and add tests.
4. **Independent review:** Run consensus, security, network, or other relevant reviews separately from implementation.
5. **Verification:** Run formatting, linting, focused tests, workspace tests, multi-process tests, and Docker/CI checks as applicable.
6. **Decision:** Record pass, fail, or blocked, with evidence and unresolved risks.
7. **Commit:** Only commit after review and verification. Never force-push. Do not deploy or start a public network without explicit authorization.

## 4. Mandatory evidence rules

- Distinguish **code inspected**, **test authored**, **test run**, and **CI passed**.
- A test passing proves only the scenario it actually exercises.
- A Docker smoke test is not a general network-security proof.
- A successful build is not proof of consensus safety.
- AI-generated reviews are advisory and may miss defects or produce false positives.
- Every security or consensus finding must include file/function references and a reproducible explanation where possible.
- If a required test cannot be run, report it as not run; do not mark it passed.
- Keep the consensus maturity marker unchanged unless a separately documented, evidence-backed review approves a change.

## 5. Repository permissions and safety boundaries

For the initial workflow:
- Read access and analysis are unrestricted within the connected repository permissions.
- Changes must be narrowly scoped and reviewed before commit.
- No force pushes, history rewrites, secret rotation, production deployment, token issuance, validator key generation for real funds, or mainnet launch.
- Do not add paid API keys or provider secrets to the repository.
- Any future automated agent must use least-privilege credentials and must not have unilateral authority to merge consensus or cryptography changes.

## 6. Cost policy

- Start with the existing ChatGPT and GitHub capabilities; no separate subscription per role.
- Use deterministic local tooling and GitHub Actions for formatting, linting, builds, and tests.
- Do not call paid model APIs unless the project owner explicitly approves a budget and usage limit.
- If model APIs are added later, enforce per-task budgets, rate limits, redaction, and a hard stop when the budget is reached.

## 7. Required task report

Every non-trivial task should conclude with:

- **Objective**
- **Files changed**
- **Architectural impact**
- **Consensus/security impact**
- **Tests added**
- **Commands and CI runs actually executed**
- **Observed results**
- **Known limitations**
- **Residual risks**
- **Recommended next action**

## 8. Current project constraint

KYRAX consensus remains a research prototype and is not production safe. This charter does not change that status and does not authorize testnet or mainnet launch.
