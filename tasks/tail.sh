#!/bin/bash
watch -n 10 'git log --oneline -3; echo; grep -E "^- \[x\]|BLOCKED" docs/TEAM_PLAN.md | tail -1; echo; grep -E "^- \[ \]|BLOCKED" docs/TEAM_PLAN.md | head -1; echo; git status --short | head'

