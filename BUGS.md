# Bugs and notes

The "cause" and "today" remarks describe the old Python app. The rebuild starts fresh (see PLAN.md), with no data or setting names to keep.

"Fixed" means built in the Rust version and checked by its tests or in a test browser. It hasn't been tried on a real deployment yet; reopen anything that turns out wrong.

| # | Where | What's wrong | Type | Likely cause (from reading the code) | Status |
|---|---|---|---|---|---|
| 1 | Book details | A book's name and details can't be changed after upload. | Missing feature | The server can already edit title, author, description and language (`PATCH /api/books/{id}`), but no screen uses it. Edits are limited to the owner, and only while the book isn't shared. Who may edit changes under #12. | Fixed |
| 2 | Catalog | The search box, sort and format buttons spill over the book covers and hide the match count and tag counts. Looks messy. | Visual bug | A long selected-tag label (e.g. "Mathematics › Analysis › Harmonic Analysis") can't wrap, so it widens the whole left column. `.chip` has `white-space: nowrap` (`frontend/src/app.css`), and the `aside` in `frontend/src/routes/catalog/+page.svelte` is allowed to grow. | Fixed |
| 3 | Catalog cards | Long one-word titles (`ClassicalFourierAnalysis`) are cut off mid-letter. Spotted in the screenshot for #2. | Visual bug | `.title` in `frontend/src/lib/components/CatalogCard.svelte` doesn't break long words. | Fixed |
| 4 | Admin → Tags, and tag browsing | Tags look bad. Wanted: a visual tree or graph view that shows how they're connected. In the screenshot the only sign of nesting is a small indent, and each Edit button sits far from its tag. | Improvement | The admin page (`TagManager.svelte`) and the catalog sidebar (`TagTree.svelte`) both draw an indented list with no connecting lines. Chosen layout (not a node graph): a tree with connecting lines, branches that open and close, and Edit beside each name. | Fixed |
| 5 | Submit to catalog | A book must have a proper name and details before it goes into the catalog. Personal library books need none. | New requirement | Submitting only asks for tags today. Decided: title and author are required (ISBN is not), enforced by the server too. Also decided (Q8): a submit form with the details filled in for the member to check and fix, and an optional "Fetch details" button by ISBN or title (Open Library, then Crossref). A not-empty check alone isn't enough, because the title comes from the PDF's own information or the filename, and either can be wrong (*Multilinear Algebra* shows as "ISO 15930 - Electronic document file format…"). Needs #1. Under #12, admins edit catalog details, at review and afterwards. | Fixed |
| 6 | Library → Continue reading (and the Catalog shelves) | The row runs off the right edge and the last book is cut in half. Nothing shows that it scrolls, or lets a mouse user scroll it. | Visual / usability bug | The row is meant to scroll sideways, but `.shelf` hides the scrollbar (`scrollbar-width: none`) and has no arrows, in `frontend/src/routes/library/+page.svelte` and `catalog/+page.svelte`. Suggested: arrow buttons and a fade at the edge. | Fixed |
| 7 | Catalog → book preview popup | With a long title the content is wider than the popup: it scrolls sideways and "Open details" is pushed to the edge. Should look neat. | Visual bug | Same cause as #2 and #3: a long one-word title can't break, so it widens `.panel` in `frontend/src/lib/components/BookPreview.svelte`. Also tidy the layout of the Read / In your library / Open details row. | Fixed |
| 8 | Book details → Sharing | Once a book is approved, its submitter must not be able to remove it from the catalog without an admin's approval. They should be able to request removal. Admins can remove any catalog book directly, their own included. | Rule change + new feature | Today any submitter can remove it themselves ("Remove from the catalog", `POST /api/books/{id}/unpublish`), so the server must refuse that for non-admins. Needs a removal request with a reason, which the admin approves or refuses. Submitters can still delete their personal books, and withdraw one that is still waiting for review. Decided: after an approved removal, members who already added the book keep it. The admin's "Take down" stays as the way to remove it from everyone. Under #12 the submitter's personal book is separate, so they can always delete it. | Fixed |
| 9 | Reading stats → Last 30 days | The table view looks awkward. Also noticed: under a minute of reading draws a bar the full height of the chart, with no scale to read it against. | Visual bug | `frontend/src/routes/stats/+page.svelte` lists all 30 days, mostly "0 min", in a narrow table on the left. The chart's scale tops out at the busiest day, or one minute. Suggested: list only days with reading, style the table to fit the card, and give the chart a minimum scale with labels. Keep a table of some kind: screen readers rely on it, since the chart is hidden from them. | Fixed |
| 10 | Book details | There's no way to download an uploaded file. | Missing feature | The server already sends the original file (`GET /api/books/{id}/file`, with a filename made from the title), but no screen has a Download button. Decided: anyone who can read a book can download it. | Fixed |
| 11 | Admin | The admin should be able to see who submitted what to the catalog and when, so everything can be traced. | New feature | Only the current state is stored: the uploader, the upload date and when it was published. Not who approved, rejected or took down a book, when it was submitted, or earlier rounds. Needs a history log (event, who, when, reason) that keeps the title and names even if the book or account is deleted, and an admin screen for it. Cover submit, withdraw, approve, reject, removal request and decision, removal, take-down and detail edits. Events from before it's built can't be recovered. Decided: catalog events only, not member actions such as joining or suspension. Two exceptions: account deletions and undos (#15), and an admin removing a member's personal book (Q5). | Fixed |
| 12 | Library and catalog | Personal books and catalog books must be treated as different things, with different rules, and look different in a library. | Model change | Today one record is both, and only its visibility changes. See the rules below. #1, #5, #8 and #11 depend on this, so build it first. | Fixed |
| 13 | Admin → Members | The admin should set how much each member can upload, so nobody can fill the server. | New feature | There's one 2 GB limit for everyone (`FBOOKS_USER_QUOTA_BYTES` in `.env`, needs a restart), plus 100 MB per file, and admins can't see anyone's usage. Suggested: a default limit and a per-member override set in the app, usage and limit shown in Members, and total disk space shown to the admin. Lowering a limit blocks new uploads but deletes nothing. Catalog books don't count against a member (#12); the admin's approval is what controls those. | Fixed |
| 14 | Admin roles | Admin powers need separating: who can do what, and what one admin can do to another. | New feature | There are only two roles. Admins come from `FBOOKS_ADMIN_EMAILS`, can't be added or removed in the app, and stay admin even if taken off the list. Any admin can suspend any other, including the person who runs the server. See the roles below. | Fixed |
| 15 | Accounts | Accounts need deleting, not just suspending: a soft and a hard option, and members can delete themselves. | New feature | Only suspend and unsuspend exist. See the rules below. Needs #12 and #14. | Fixed |
| 16 | First sign-in | Members must agree to terms of service, with a privacy agreement, when they first sign in. | New feature | Signing in goes straight into the app, and nothing records an agreement. See below. | Fixed |

## Personal books and catalog books (#12)

**Submitting** a book makes a **separate catalog copy**, which waits there until an admin approves it. Withdrawing or rejecting it deletes that copy; the personal book is never touched. The copy uses the same file on disk, so it takes no extra space, but it has its own details and rules.

| | Personal book | Catalog book |
|---|---|---|
| Edit its details | Its owner only | Admins only |
| Remove it | Its owner; admins for members' books; owners for members' and admins' books | Admins only, after it's accepted. The submitter can request it |
| When an admin removes it from the catalog | | Members who added it keep it. The submitter's personal book isn't touched |
| In a library | Looks normal | Highlighted as a catalog book |

- Members can add a catalog book to their library. It keeps the catalog's details, so admin corrections show up.
- Starting to read a catalog book adds it to the reader's library, so a later removal doesn't cut them off.
- A personal book becomes a catalog book only by submitting it and an admin approving. While it waits, the owner can withdraw it.
- Progress, notes, bookmarks and personal tags belong to each member, for both kinds.
- A catalog book that was removed is deleted for good once no member has it. The file is deleted when no book uses it.

Defaults I filled in (change any of them):

- The catalog book counts against nobody's storage quota.
- The submitter's library shows their personal book only, not both.
- "Take down" removes a book from the catalog and from every member's library, and blocks the same file from being submitted again. The submitter's personal book stays unless an admin removes it too.

Decided: an admin sees **titles only** of members' personal books, and can remove them, but can't open them. The same limit applies to the **owner**, who also sees titles of admins' books. Today admins see nothing unless a book is waiting for review, and the app tells members "Only you can see this book", so that wording must change.

Notes for building it:

- Tables that point at a book: `LibraryItem`, `BookTag`, `LibraryItemTag`, `ReadingProgress`, `Annotation`, `ReadingSession`, `Report`.
- The "already uploaded" check (same owner, same file) must ignore catalog books.
- A rejection reason must be kept outside the copy that rejection deletes.
- Notes, reading position and reading time are deleted along with a book today (`ON DELETE CASCADE`). For Q10 and Q11 they must outlive it: keep the title with them, and clear the link instead.
- `Book.owner_id` deletes the book when its account is deleted. A catalog book needs an optional "submitted by" instead, so it survives.

## Roles (#14, decided: an owner above the admins)

The **owner** is whoever runs the server (the email in `FBOOKS_OWNER_EMAILS`). The owner is the **superuser**, with every privilege except opening other people's personal books and reading their notes (highlights and bookmarks included).

**Admins** are promoted from members: a person first joins as a member, then the owner upgrades them in the app. Only the owner can do this, or turn an admin back into a member.

| What | Member | Admin | Owner |
|---|---|---|---|
| Read, add, edit and delete their own personal books | yes | yes | yes |
| Submit to the catalog, request removal | yes | yes | yes |
| Approve, edit, remove and take down catalog books; tags; reports | | yes | yes |
| See titles of members' personal books, and remove them | | yes | yes |
| See titles of admins' personal books, and remove them | | | yes |
| Invite and suspend members, set upload limits | | yes | yes |
| See the catalog history | | yes | yes |
| Appoint or remove admins, suspend an admin | | | yes |
| Soft delete a member (reason required) | | yes | yes |
| Soft delete an admin, hard delete members and admins | | | yes |
| Delete their own account | yes | yes | no |

Nobody can suspend, demote or delete an owner, other owners included, and owners can't delete themselves in the app. Owner status changes only through the `.env` list; someone taken off it becomes a member. Admins and owners can open catalog books and books submitted for review, but not personal books. Nobody can open another person's personal books or read their notes in the app. (Whoever runs the server can still reach the database directly.)

Build note: read owner status from the list each time rather than storing it. Today sign-in only ever promotes, never demotes.

## Deleting accounts (#15)

| | Soft delete | Hard delete | Deleting yourself |
|---|---|---|---|
| Who | Admins (members only) and the owner, with a reason | Owner only, no reason needed | Any member or admin |
| What happens at once | Locked out, except for downloading their personal books | Account and personal books deleted; only an owner can invite them back | Warned first, then personal books and account deleted |
| Download first | Yes | No | No, but the warning should say to download first |

- Catalog books they submitted stay in the catalog (#12).
- Someone removed by an admin or an owner can only be invited back by an owner. Build note: remember who they were after the account is gone, or any new invite would let them in.
- Suspend stays as it is: a temporary block that deletes nothing.
- Every account deletion and undo goes into the admin history: who, whom, when, and the reason if there is one.
- "Permanently removed" is not true of backups: `backup.sh` keeps book files for good. The warning must say so, or the backup script must change.
- A soft-deleted person still needs the Tailscale share to download, so remove it afterwards.
- Build note: that person needs a sign-in that allows downloading and nothing else.

Filled in by me (change any of them):

- A soft delete can be undone, by whoever did it or by an owner, until the 7-day download period ends. Then the account is deleted for good.
- The download is one zip of their personal books, with their notes and bookmarks.
- The reason is shown to the person and kept in a record.

Decided: the download period is **7 days**.

## Terms of service and privacy (#16)

- Members agree when they first sign in, before they can use anything.
- The privacy agreement includes: the owner never opens members' or admins' personal books, or reads their notes, highlights or bookmarks, **including directly in the database or files**. This is a promise; the software can't prevent someone who runs the server from looking. Catalog books and books submitted for review are not private.

Filled in by me (change any of them):

- It also says who can see the titles of personal books, what admins can remove, that members may only submit what they're allowed to share, how deletion works, and that backups keep copies of files.
- The date and version agreed to are recorded. A changed version must be agreed to again.
- Someone who declines can't use fbooks, but can still sign out or delete their account.

## Agreed answers to design questions

| # | Question | Agreed answer |
|---|---|---|
| Q1 | What does "Take down" do, next to an ordinary removal? | Removes it from the catalog and every member's library, and blocks that file. The submitter's personal book stays |
| Q2 | The same file is submitted while it's already in the catalog, or waiting for review | Refuse, and offer "Add it from the catalog" |
| Q3 | A member edits their personal book while it waits for review | The submission keeps what was sent. Withdraw and resubmit to change it |
| Q4 | Can an admin act on another admin's or an owner's personal books and limits? | No, admins act on members only. Any admin can manage any catalog book, whoever submitted it |
| Q5 | An admin removes a member's personal book | A reason is required, the member sees it, and it goes in the history (an exception to "catalog events only") |
| Q6 | How do people learn of approvals, refusals and removals? fbooks sends no email | A notice in the app |
| Q7 | Several emails in `FBOOKS_OWNER_EMAILS` | All are owners, and can't act on each other. Someone taken off the list becomes a member |
| Q8 | Which book details are stored? Today: title, author, description, language | Add optional ISBN, publisher, year and edition, with the "Fetch details" button (#5) |
| Q10 | A book is taken down or deleted: what happens to notes and highlights on it? Today members lose access to them | Let the member still read and export their notes |
| Q11 | Deleting a book also erases the time spent reading it from stats | Keep the reading time |
| Q12 | A better scan or new edition of a catalog book | Add it as a new book and link the two. Never swap the file, since notes are tied to places in it |
| Q13 | Submitting needs a tag, and no tag fits. Members can't create catalog tags | The member suggests one, and the admin accepts or changes it at review |
| Q14 | A member has a personal copy and adds the same file from the catalog | Say "You already have this", and let them choose |
| Q15 | Is the member allowed to share what they submit? | A tick box on submitting, kept in the history |
| Q16 | A removed catalog book should go back | An admin can restore it while anyone still has it |
| Q17 | A member reads a catalog book without adding it, and it's then removed | Starting to read adds it to their library |
| Q18 | A member removes a book that's no longer in the catalog, so they can't add it again | Warn them first, instead of offering Undo |
| Q19 | What happens to a deleted person's notes, reading history and pending submissions? | Deleted with the account; pending submissions are withdrawn. Approved catalog books stay |
| Q20 | Someone declines changed terms but has books here | Offer the same download as a soft delete before locking them out |
| Q21 | The history keeps the names of people who deleted themselves | The terms say so |
| Q22 | Restoring a backup brings back deleted accounts and books | The deletion warning and the terms say so |
| Q23 | Can a take-down be restored, as in Q16? | No. Take-downs are final, as today. Q16 covers ordinary removals |
| Q24 | "Fetch details" sends a title or ISBN to outside services | The terms say so |
| Q25 | Can someone who was removed be invited back? | Only by an owner |
