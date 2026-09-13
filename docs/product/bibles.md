# Zefania XML Bible design

## Confirmed product decisions

- Build Bible support immediately after the local song slice, before playlists and cloud sync.
- Users import their own Zefania XML files. No bundled translation or download catalogue.
- Support multiple translations, book/chapter browsing, reference and range lookup, verse-text search, and passage presentation.
- Start each verse on its own slide; split long verses into readable continuation slides.
- Preserve basic emphasis, including italics. Show reference and translation name. Omit notes and cross-references.

## Operator workflow

Bibles is an operator route beside Songs. The empty state offers Import Zefania XML. A native picker selects an uncompressed .xml file. Show progress, cancel, a summary of translation metadata/book and verse counts, and warnings before committing the import. Imported translations remain local and readable after restart without the original XML file.

The library lists translations by display name, language and source identifier when present. Select a translation, browse books/chapters, or enter a reference. Passage selection changes Preview only. Go Live captures the selected passage with its text, emphasis, reference labels, translation name and layout; Next/Previous follows that frozen passage, not the entire Bible. It stops at the last continuation slide of the selection.

Changing translation, selection, search or import state never changes live output. Blackout and display recovery use the same controls and contracts as songs. There is one translation per presentation; parallel translations are outside this milestone.

## Supported import profile

Use the Zefania XML Bible hierarchy XMLBIBLE / BIBLEBOOK / CHAPTER / VERS. Import source book numbers/names, chapter numbers and verse numbers rather than assuming a complete 66-book Bible. Partial Bibles and additional books are allowed. Preserve source ordering for browsing and passage expansion; do not fabricate missing verses or translate book names.

Recognize the long uppercase names and schema-declared lowercase/compact aliases from the referenced zef2005 schema. Keep the alias map explicit and tested, rather than making XML generally case-insensitive. Resolve namespace-qualified names by local name only for the supported Bible vocabulary; unrelated XML formats remain rejected. Accept missing version metadata; an unknown version receives a warning if the supported structural profile validates. This is a documented supported profile, not a claim of universal Zefania/XSD conformance.

Accept UTF-8 and BOM-declared UTF-16 XML. Reject other encodings with an actionable UTF-8 conversion message. Limit the initial source file to 50 MiB and nesting to 64 levels, with visible errors; stream/parse outside main and audience. Reject DTDs/entity declarations and external resolution; never fetch schemaLocation, styles, links or other URLs. Decode standard XML/numeric character entities as text, never HTML.

Use vnumber, or the schema's v alias when vnumber is absent; conflicting values fail validation. Preserve an optional numeric e end verse as a combined range. A reference intersecting that range selects the whole combined entry once; label it as a range, never invent separate constituent verse text. Reject overlapping/duplicate verse addresses, duplicate book/chapter identities, missing required address values, malformed XML, empty translations and unsupported address extensions with an import report. Missing chapters/verses are allowed; a requested unavailable reference produces an explicit message.

## Text and emphasis normalization

Represent verse content as ordered text runs with only bold/italic flags and explicit line breaks. Parse STYLE fs values italic/emphasis as italic and bold as bold; normal resets inherited emphasis. For legacy css, recognize only font-style italic/normal and font-weight bold/normal/700. fs takes precedence over legacy css on the same element. Do not inject source CSS into the renderer. Other styling is removed with a summary warning while retaining its text.

Preserve nested emphasis and word boundaries. Preserve BR as a line break. Flatten GRAM wrappers to their text while discarding grammatical metadata. Exclude NOTE and XREF subtrees entirely, including their text; exclude chapter CAPTION/PROLOG/REMARK and application metadata from verse bodies. Preserve superscript text as normal text unless it belongs to an excluded note/reference; report lost superscript styling. Unknown inline elements with text fail the supported-profile check, rather than silently losing or misclassifying scripture. Metadata and warning previews use escaped text.

Normalize ordinary XML indentation whitespace without joining adjacent words. Search indexes plain verse text after normalization, excluding omitted notes/references. Keep normalized runs for rendering and plain text for indexing; do not rebuild verse text from the index.

## Import integrity and translation management

Compute a source content hash. The same bytes imported again select the existing translation with an Already imported message. A different file with the same source identifier/name is a separate translation; never silently replace an existing translation. A local display-name edit disambiguates copies without editing scripture text.

Stage parsing and indexing under an import-job identity. Keep incomplete imports hidden. Confirmation atomically promotes the translation, normalized content and index to readable status. Cancel/failure leaves no visible partial translation; restart cleans abandoned staging. Queue one import at a time, batch database writes with yields between staging batches so regular song saves remain responsive, and keep the final visibility transaction short.

Keep source title, identifier, language, publisher and rights metadata when available. These are descriptive metadata, not proof of permission to redistribute. Preserve the original source as a managed local file for diagnosis/reimport. Translation text is read-only; display name is editable. Removal requires confirmation, removes it from browsing/search, and does not alter a live captured passage. Future playlist references retain their own captured text or report unresolved source explicitly.

Bible source files and verse corpora remain device-local in this milestone. Before any later Bible cloud transfer, make a separate product decision about what may synchronize; do not implicitly upload imports as generic media. No extra runtime permission prompt is introduced for importing the user's chosen file.

## Reference lookup and search defaults

Accept an imported full/short book name followed by chapter and optional verse: John 3, John 3:16, John 3:16-18, John 3:16-4:2. Ranges remain within one book. Book-name matching is Unicode case-insensitive and whitespace-normalized. Ambiguous aliases require selecting a book. The browse controls work even when source names are missing, using Book {number}. No fuzzy guess may silently select another book.

Selecting a chapter selects all existing verse entries in it. Ranges with missing entries show the missing addresses before presentation; do not silently skip requested content. Limit one selection to 200 source verse entries and explain how to select a shorter range when exceeded. Cross-book and discontiguous references are outside the first version.

Text search covers the selected translation, using Unicode-aware case folding and literal substring matching. Search text is not executable SQL or raw FTS syntax. Return results in source book/chapter/verse order with paginated results of 50. Search queries cancel or supersede earlier requests; an older result cannot replace a newer query. A later optimization may change indexing without changing these matching semantics.

## Passage layout

Use the shared 1920×1080 scene space. Initial Bible style: bundled Noto Sans regular/bold/italic, 64 px verse text, 1.25 line height, a text box inset 120 px from the sides and top with 680 px height; reserve a separate footer area for 36 px reference/translation labels. These are initial design defaults, not source XML formatting. Unsupported font glyphs require visible preview feedback rather than silent missing-character output.

Each source verse entry begins a new slide. Split overflowing verses at measured line/word boundaries; split unusually long unbroken text by grapheme without loss. Carry emphasis across fragments. Never reduce font size to cram in an entire verse. Footer includes book, chapter, verse/range, translation display name and continuation fraction when needed. Footer overflow is a preview error requiring a shorter local display name before Go Live.

Layout is resolved after fonts load and copied into the frozen sequence; use the same component in Preview and audience. Moving through continuation slides is ordinary cue navigation. The existing local background can be selected in Bible preview and is captured at Go Live; source XML cannot choose backgrounds or styling.

## Format evidence and limits

The upstream project points to Zefania's schema documentation and documents combined verse ranges using e. A preserved zef2005.xsd was inspected for STYLE fs/css, VERS vnumber/v/e, NOTE/XREF, GRAM, BR and aliases. Some linked element-documentation pages could not be retrieved. Import tests must therefore verify the supported profile against committed synthetic fixtures and user-provided representative files; no production import compatibility is claimed yet.

- [Zefania upstream project](https://sourceforge.net/projects/zefania-sharp/)
- [Upstream-linked schema documentation](https://bgfdb.de/zefaniaxml/bml/)
- [Preserved zef2005 schema](https://raw.githubusercontent.com/kohelet-net-admin/zefania-xml-bibles/master/Schema/zef2005.xsd)

## Synthetic fixture seed

The implementation must supply fixtures generated from this synthetic text, not bundled real translations. Manual testers do not need to source a Bible to verify the core behavior.

```xml
<?xml version="1.0" encoding="UTF-8"?>
<XMLBIBLE biblename="Manual Test A" type="x-bible">
  <INFORMATION><title>Manual Test A</title><identifier>manual-a</identifier><language>eng</language></INFORMATION>
  <BIBLEBOOK bnumber="43" bname="John" bsname="Jn">
    <CHAPTER cnumber="3">
      <VERS vnumber="16">Alpha <STYLE fs="italic">gentle</STYLE> omega.<NOTE>Hidden note token.</NOTE></VERS>
      <VERS vnumber="17"><STYLE fs="bold">Second</STYLE> sample verse.</VERS>
      <VERS vnumber="18">Third sample verse.<XREF>Hidden cross-reference token.</XREF></VERS>
    </CHAPTER>
  </BIBLEBOOK>
</XMLBIBLE>
```

Derived fixtures: Manual Test B uses distinct text at the same addresses; long-verse repeats numbered synthetic phrases until at least three continuation slides are required; combined-range contains vnumber=16 and e=17; malformed truncates a closing tag; duplicate repeats verse 16; unsafe declares a DTD/entity. These fixture variants must be actual files supplied with B01/B04 and listed in manual-test instructions.
