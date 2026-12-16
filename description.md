lorebook-core for cm: cm's memory moves onto lorebook

- The landed export (schema V6): the store keeps the export as main has it (set_landed, landed, unlanded, waiting); land() writes the files that differ from it, so a change with no carrier (a lesson, a retire, an area, a discarded file) lands too. discard/discards mark files of main for removal.
- Subject::Numbered: a numbered draft takes its number at once (cm's memory add), or keeps a number given before (a host moving its drafts over).
- Store::take: one record as a file says it (cm's adopt).
- at is a date or a UTC time (YYYY-MM-DDTHH:MM:SSZ): at_of_unix, unix_of_at, is_at.
- put_translation takes &self (a cache, no write lock).
- Reading cm's old export: cm_files (no history/), complete_replaces, break_cycles (a why link that closes a cycle with replaces is dropped; lb import reports it as why_dropped).