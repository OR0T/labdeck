# Files

Anyone signed in can browse, view, download, and upload files anywhere the server's user has read or write permission, matching the reach of the terminal. Deleting, renaming, and moving files are not supported.

- Uploads go to the currently open folder, up to 2 GiB per file, and prompt before overwriting an existing file.
- PDFs opened from the Files (파일) screen use the same viewer as the [Papers](papers.md) screen, without handwriting.
- File names and contents are never logged.

## Attachments and Claude messages

- Files attached to a Claude Code message are stored under `~/.local/share/labdeck/attachments` and their path is inserted into the message. Each attachment can be up to 100 MiB and is deleted after 30 days.
- Typing `/` in a Claude Code message suggests commands and skills from the pane's project, `~/.claude`, and installed plugins.
- When a session starts waiting for an answer, labdeck shows a notice and puts the count of waiting sessions in the page title. No notifications are sent while the app is closed.
