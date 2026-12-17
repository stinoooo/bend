# Development workflow

Keep changes focused and review the staged diff before committing. Use Conventional Commits with a concise, meaningful subject. Add a body when it explains technical context or a breaking change. Preserve legitimate attribution and keep commit messages free of promotional or generated-by signatures.

Pull requests should explain what changed, why it changed, and how it was actually tested. Include breaking changes, screenshots, security implications, and known limitations when relevant. Do not claim checks that were not run.

Assign each pull request to `stinoooo` and add labels that describe the work, such as `enhancement`, `bug`, or `documentation`. Delete its feature branch after merge. Keep the default branch and any active work branches.

If you use local agent skills, invoke `github-commit` and `github-pull-request` when preparing commits and pull requests. The communication rules above apply to every contributor.

Review new files for secrets, local databases, agent histories, and generated outputs before staging. `.gitignore` only affects untracked files. If a private file is already tracked, remove it from the index with `git rm --cached` while retaining the local file; review the change before committing. Keep machine-specific ignore patterns in `.git/info/exclude` or a global Git ignore file. Keep shared project instructions, source, migrations, lockfiles, documentation, and required attribution in version control.
