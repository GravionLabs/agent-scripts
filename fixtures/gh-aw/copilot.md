---
on:
  workflow_dispatch:
    inputs:
      path:
        description: The file to review
        required: true
engine:
  id: copilot
  model: gpt-5
tools:
  bash: true
  edit:
timeout-minutes: 30
---

Review ${{ inputs.path }}.
