# Interface language for built-in menu labels

[design] The selected interface language also translates NVForever's own built-in
menu labels, including the Pip-Boy fallback and XML game-string fallback. A string
defined by a plugin keeps priority and is displayed verbatim, even when it happens
to match an English translation key. Item, quest and dialogue text is not translated
by this table.

[design] Save-menu descriptions and photo-mode labels, choices and hints use the
existing `fnv_util::words` table. Translate the template before substituting save
names, player names and other runtime values. Measure photo tab widths after
translation so their spacing follows the displayed words. English remains the
default; this does not change code-page selection or encoding detection.

[design] A language change refreshes existing XML built-in labels through the
normal trait setter, preserving dependency invalidation and value generations.
Only traits still marked as built-in labels are refreshed; script-written and
plugin-defined values stay unchanged. Photo-mode redraw keys include the language
generation.
