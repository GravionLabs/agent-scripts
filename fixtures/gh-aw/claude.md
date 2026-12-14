---
name: Issue triage
description: Triage an issue and suggest labels.
on:
  issues:
    types: [opened]
  workflow_dispatch:
    inputs:
      focus:
        description: What to look at first
        required: true
      depth:
        description: How deep to look
        type: choice
        options: [quick, full]
        default: quick
engine:
  id: claude
  model: claude-sonnet-4-5
  max-turns: 12
tools:
  bash: ["git status", "make:*"]
  edit:
  web-fetch:
  github:
    toolsets: [issues]
timeout-minutes: 15
permissions:
  contents: read
network: defaults
runs-on: ubuntu-latest
safe-outputs:
  add-labels:
    max: 3
---

# Triage

Triage issue #${{ github.event.issue.number }} of ${{ github.repository }}: "${{ github.event.issue.title }}".
Look at ${{ inputs.focus }} first, ${{ github.event.inputs.depth }} depth.
Answer as JSON: {"labels": []}.
