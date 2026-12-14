# Bluink

Bluink is a local writing and publishing workspace. You collect, write and
organise notes in your browser, then publish them as PDF, Word, EPUB, HTML or a
website. Your project stays on your computer.

## Start writing

Install Bluink with Node.js 26 or newer, then start it:

```sh
npm install --global bluink@alpha
bluink
```

The first time, Bluink creates your default project and opens it in your
browser. Keep the terminal window open while you write; to quit, press Ctrl+C
or close the window. Next time, run `bluink` again from any folder. Run
`bluink --help` to see every command.

Your default project lives in Bluink's application data folder
(`%LOCALAPPDATA%\Bluink` on Windows, `~/Library/Application Support/Bluink` on
macOS, `~/.local/share/bluink` on Linux). `bluink projects list` shows where.

To keep a project in a folder of your choice, create it there and open it by
folder or by name:

```sh
bluink init my-novel
bluink -P my-novel
bluink --project-name my-novel
bluink projects default --project-name my-novel
```

The first project you create becomes your default. Bluink never picks a project
from the folder you are in, and never turns a folder into a project unless you
run `bluink init` there. A project folder holds `project.sqlite3` and its local
history in `history.git`. Keep it on a local disk outside OneDrive, Dropbox or
iCloud folders; use sync, below, to work on more than one device.

To update, run `npm install --global bluink@alpha` again.

## Export from the command line

Find a note's ID with `bluink notes`, then export it. Commands use your default
project unless you add `-P <folder>` or `--project-name <name>`. Output paths
must be new; Bluink does not overwrite an existing export.

```sh
bluink notes
bluink notes "chapter one"
bluink export docx NOTE_ID -o new-note.docx
bluink export pdf NOTE_ID --include-linked -o new-book.pdf
bluink publication list -P my-novel
bluink publication generate PUBLICATION_ID -P my-novel --format docx -o new-publication.docx
```

HTML, websites, PDF and Word share reusable publication themes. Use the app's
Publication themes workspace to create a theme, preview all four outputs, and
apply shared or format-specific appearance overrides.

## History and sync

Local history works offline without an installed Git executable. To exchange
changes between devices, connect a local bare repository or an SSH/HTTPS Git
URL. HTTPS and SSH repositories need Git 2.39 or later (and Git LFS 3 for
attachments) and use your Git sign-in: Git Credential Manager for HTTPS, your
SSH agent and keys for SSH. Close any server using the same project before a
standalone sync or restore.

```sh
bluink history --limit 10
bluink sync connect /absolute/path/to/writing.git --create
bluink sync
bluink sync status
bluink sync clone /absolute/path/to/writing.git second-copy
bluink restore CHECKPOINT_ID --item NOTE_ID
bluink restore CHECKPOINT_ID --item NOTE_ID --confirm REVIEW_TOKEN
```

A device keeps one copy of each project. Cloning, importing or restoring a
project this device already has needs `--replace`; the current copy is renamed
aside, not deleted.

A restore without `--confirm` prints a preview only; confirm with the
`reviewToken` from that preview. A changed project needs a fresh preview.
Without `--item`, the whole project is restored. `bluink sync disconnect`
removes only the destination. Archiving or deleting removes content from the
current version only: earlier checkpoints, and any destination they were synced
to, keep it.

## Installation details

The package supports Windows x64, Linux x64 with glibc, and macOS arm64. npm
installs Bluink's native part for your machine as one of the optional
`@bluink/cli-*` packages (`@bluink/cli-win32-x64`, `@bluink/cli-linux-x64-gnu` or
`@bluink/cli-darwin-arm64`), and Node.js loads it. No package runs an install
script, so npm's default script policy needs no exceptions; don't install with
`--omit=optional`, which skips the native part.

Exact npm dependencies provide the compiled web interface and fonts. The PDF
engine, Typst, is built into the native part; Word is generated natively with
embedded offline fonts. Installation needs network access; everyday use works
offline, with no resource downloads, compiler or Python installation. Calendar
versions use YY.M.BUILD with an optional prerelease suffix.

## Licensing

Bluink-owned backend code is MPL-2.0; the compiled frontend is proprietary.
Component licences and third-party notices accompany their packages. Public
source and build verification are linked from the release's repository metadata.

For documentation, product information and feedback, visit
[bluink.app](https://bluink.app).
