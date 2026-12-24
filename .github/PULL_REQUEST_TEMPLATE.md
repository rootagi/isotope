## Summary
<!-- Briefly describe what changed and why. -->

## Type of Change
- [ ] Bug fix
- [ ] New feature / UX enhancement
- [ ] Security / OPSEC hardening
- [ ] Documentation / CI / Refactor

## Checklist
- [ ] `cargo check --workspace --all-targets` passes
- [ ] `cargo test --workspace` passes (new tests added where appropriate)
- [ ] No secrets, keys, `.vault`, `.id`, or runtime artifacts are committed
- [ ] OPSEC impact considered (metadata leaks, typing indicators, disk writes, zeroization)
- [ ] Docs updated if user-facing behavior or shortcuts changed
