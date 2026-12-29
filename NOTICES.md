# Notices

Worship Badi's own code is under the [MIT License](LICENSE). The texts and the font below are not ours. The hymns and three of the Bibles are in the public domain, with one exception for the King James Version in the United Kingdom. The Tagalog and Cebuano Bibles are under CC BY-SA 4.0, and so are our files of them.

The app downloads a Bible when you ask for it; none is in the app itself.

## King James Version

[site/public/bibles/kjv-0be9af1f.xml.gz](site/public/bibles/kjv-0be9af1f.xml.gz) holds the King James (Authorized) Version of the Bible in the standard text of 1769: 66 books, 31,102 verses.

- **Source:** the USFX file of `eng-kjv2006` at [eBible.org](https://ebible.org/find/details.php?id=eng-kjv2006), dated 15 November 2026, "brought to you courtesy of the Crosswire Bible Society and eBible.org".
- **What we changed:** only the file format. Strong's numbers, footnotes, headings, psalm titles, the notes at the end of the letters, paragraph marks and the marks around added words are left out. The words of the verses are unchanged.
- **Rights:** public domain outside the United Kingdom.
- **In the United Kingdom** the Crown holds the right to print this translation, under letters patent that never expire. [eBible.org's copyright page](https://ebible.org/eng-kjv2006/copyright.htm) says that you need permission to print it there or to import printed copies, and that Cambridge University Press, Oxford University Press and Collins have the exclusive right to print it. We found no rule about showing it with an app. Cambridge explains [how to ask](https://www.cambridge.org/bibles/about/rights-and-permissions/).

## Berean Standard Bible

[site/public/bibles/bsb-efc9e355.xml.gz](site/public/bibles/bsb-efc9e355.xml.gz) holds the Berean Standard Bible: 66 books, 31,086 verses.

- **Source:** the USFX file of `engbsb` at [eBible.org](https://ebible.org/find/details.php?id=engbsb), dated 25 December 2026.
- **What we changed:** only the file format. Strong's numbers, footnotes, headings, the references under them and psalm titles are left out. The words of the verses are unchanged.
- **Rights:** public domain. Contributor: BSB Publishing, LLC.

## World English Bible

[site/public/bibles/web-a5d0e3ab.xml.gz](site/public/bibles/web-a5d0e3ab.xml.gz) holds the World English Bible, 2020 stable text edition, in the edition that writes God's name as "LORD": 66 books, 31,098 verses.

- **Source:** the USFX file of `engwebp` at [eBible.org](https://ebible.org/find/details.php?id=engwebp), dated 25 December 2026.
- **What we changed:** only the file format. The preface, the glossary and the books outside the 66 are left out, and so are Strong's numbers, footnotes, cross-references, psalm titles, the letters of Psalm 119 and the speakers in the Song of Solomon. Five verses that have only a footnote in the source (Luke 17:36, Acts 8:37, 15:34 and 24:7, Romans 16:25) are not in the file. The words of the verses are unchanged.
- **Rights:** public domain. "World English Bible" is a trademark of eBible.org, which asks that a changed text no longer has that name.

## Tagalog Unlocked Literal Bible

[site/public/bibles/tgl-05cba29a.xml.gz](site/public/bibles/tgl-05cba29a.xml.gz) holds the Tagalog Unlocked Literal Bible: 66 books, 31,095 texts, 6 of them for more than one verse.

- **Copyright** © 2018 [Door43 World Missions Community](https://door43.org/), under the [Creative Commons Attribution-ShareAlike 4.0 licence](https://creativecommons.org/licenses/by-sa/4.0/). Our file has the same licence.
- **Source:** the USFX file of `tglulb` at [eBible.org](https://ebible.org/find/details.php?id=tglulb), from source files dated 12 December 2025.
- **What we changed**, not Door43:
  - The file format. Two psalm titles that stood apart (Psalms 9 and 90) are left out; the others are part of verse 1, as in the source.
  - In 1 Chronicles 8:17, 19, 20, 22, 23, 24 and 26 and Daniel 4:28 the source has only "-", because their text is in the verse that follows. They are joined with it: 1 Chronicles 8:17–18, 19–21, 22–25 and 26–27, Daniel 4:28–29.
  - 24 invisible control characters are taken out.
  - The book names EZRA, JUAN and Mga taga-Efeso are written Ezra, Juan and Mga Taga-Efeso.
  - The words of the verses are unchanged, and so are their slips.

## Biblica® Open Ang Pulong sa Dios

[site/public/bibles/ceb-1784fe3a.xml.gz](site/public/bibles/ceb-1784fe3a.xml.gz) holds the Cebuano Bible: 66 books, 30,552 texts, 457 of them for more than one verse, as in the source.

> Biblica® Open Ang Pulong sa Dios™
> Katungod sa pagmantala © 2009, 2010, 2014, 2024 Biblica, Inc.
> Biblica® Open Cebuano Contemporary Bible™
> Copyright © 2009, 2010, 2014, 2024 by Biblica, Inc.
> “Biblica” narehistro kini nga tatak sa United States Patent ug Trademark Office sa Biblica, Inc.
> Gigamit pinaagi sa pagtugot.
> “Biblica” is a trademark registered in the United States Patent and Trademark Office by Biblica, Inc.
> Used with permission.

- **Licence:** [Creative Commons Attribution-ShareAlike 4.0](https://creativecommons.org/licenses/by-sa/4.0/). Our file has the same licence.
- **The original** Work by its copyright holders is available for free at [www.biblica.com](https://www.biblica.com) and [open.bible](https://open.bible).
- **Source:** the USFX file of `cebocb` at [eBible.org](https://ebible.org/find/details.php?id=cebocb), from source files dated 30 April 2025.
- **What we changed**, not Biblica:
  - The file format. Headings, the references under them, psalm titles, the letters of Psalm 119, the speakers in the Song of Songs, footnotes and cross-references are left out.
  - Where a bracket round a disputed verse opens at the end of the verse before, it stands at the start of the verse it belongs to.
  - No-break spaces are plain spaces, and there is none between two quotation marks.
  - The words of the verses are unchanged.

## Hymns

[assets/starter/sample.wbservice](assets/starter/sample.wbservice) holds 17 hymns. Their words are in the public domain. Each was copied from a book printed before 1931 and checked against a scan of the page. The text files in [assets/starter/hymns/](assets/starter/hymns/) name the book, the page and the scan for every hymn. We modernized spacing and some punctuation. We added the division into slides, and the chords of *Amazing Grace*.

| Book | Hymns |
|---|---|
| [The Hymns and Hymn Writers of the Church: An Annotated Edition of The Methodist Hymnal](https://archive.org/details/hymnshymnwriters00meth) (New York: Eaton & Mains, 1911) | A Mighty Fortress; All Hail the Power of Jesus' Name; Amazing Grace; Blessed Assurance; Come, Thou Fount; Doxology; Holy, Holy, Holy; Joy to the World; Just As I Am; Rock of Ages; Silent Night; What a Friend We Have in Jesus; When I Survey the Wondrous Cross |
| [The Church Hymnary, Revised Edition](https://archive.org/details/churchhymnaryrev0000unse_u8a1) (Oxford University Press, 1929 printing) | Be Thou My Vision; Crown Him with Many Crowns |
| [Church Hymnal](https://archive.org/details/churchhymnal00menn) (Scottdale, Pennsylvania: Mennonite Publishing House, 1927) | It Is Well with My Soul |
| [Great Songs of the Church](https://archive.org/details/greatsonchur00jorg) (Louisville: Word and Work, 1921) | Nothing but the Blood |

## Included pictures

The eight pictures in [assets/backdrops](assets/backdrops/) were drawn for Worship Badi by a program of our own. They are for the background of the app's own windows and of themes. They are part of the app and under its licence.

## Manrope

The app's own windows are set in [assets/font](assets/font/): four weights of [Manrope](https://github.com/googlefonts/manrope) (500, 600, 700 and 800), made from the variable font of Google Fonts.

- **What we changed:** each weight is a file of its own, without hinting, and the family is named "Worship Badi UI", so that slides set in a Manrope of your own stay as they are.
- **Licence:** the SIL Open Font License 1.1. Our files have the same licence:

> Copyright 2018 The Manrope Project Authors (https://github.com/googlefonts/manrope)
>
> This Font Software is licensed under the SIL Open Font License, Version 1.1.
> This license is copied below, and is also available with a FAQ at:
> http://scripts.sil.org/OFL
>
>
> -----------------------------------------------------------
> SIL OPEN FONT LICENSE Version 1.1 - 26 February 2007
> -----------------------------------------------------------
>
> PREAMBLE
> The goals of the Open Font License (OFL) are to stimulate worldwide
> development of collaborative font projects, to support the font creation
> efforts of academic and linguistic communities, and to provide a free and
> open framework in which fonts may be shared and improved in partnership
> with others.
>
> The OFL allows the licensed fonts to be used, studied, modified and
> redistributed freely as long as they are not sold by themselves. The
> fonts, including any derivative works, can be bundled, embedded,
> redistributed and/or sold with any software provided that any reserved
> names are not used by derivative works. The fonts and derivatives,
> however, cannot be released under any other type of license. The
> requirement for fonts to remain under this license does not apply
> to any document created using the fonts or their derivatives.
>
> DEFINITIONS
> "Font Software" refers to the set of files released by the Copyright
> Holder(s) under this license and clearly marked as such. This may
> include source files, build scripts and documentation.
>
> "Reserved Font Name" refers to any names specified as such after the
> copyright statement(s).
>
> "Original Version" refers to the collection of Font Software components as
> distributed by the Copyright Holder(s).
>
> "Modified Version" refers to any derivative made by adding to, deleting,
> or substituting -- in part or in whole -- any of the components of the
> Original Version, by changing formats or by porting the Font Software to a
> new environment.
>
> "Author" refers to any designer, engineer, programmer, technical
> writer or other person who contributed to the Font Software.
>
> PERMISSION & CONDITIONS
> Permission is hereby granted, free of charge, to any person obtaining
> a copy of the Font Software, to use, study, copy, merge, embed, modify,
> redistribute, and sell modified and unmodified copies of the Font
> Software, subject to the following conditions:
>
> 1) Neither the Font Software nor any of its individual components,
> in Original or Modified Versions, may be sold by itself.
>
> 2) Original or Modified Versions of the Font Software may be bundled,
> redistributed and/or sold with any software, provided that each copy
> contains the above copyright notice and this license. These can be
> included either as stand-alone text files, human-readable headers or
> in the appropriate machine-readable metadata fields within text or
> binary files as long as those fields can be easily viewed by the user.
>
> 3) No Modified Version of the Font Software may use the Reserved Font
> Name(s) unless explicit written permission is granted by the corresponding
> Copyright Holder. This restriction only applies to the primary font name as
> presented to the users.
>
> 4) The name(s) of the Copyright Holder(s) or the Author(s) of the Font
> Software shall not be used to promote, endorse or advertise any
> Modified Version, except to acknowledge the contribution(s) of the
> Copyright Holder(s) and the Author(s) or with their explicit written
> permission.
>
> 5) The Font Software, modified or unmodified, in part or in whole,
> must be distributed entirely under this license, and must not be
> distributed under any other license. The requirement for fonts to
> remain under this license does not apply to any document created
> using the Font Software.
>
> TERMINATION
> This license becomes null and void if any of the above conditions are
> not met.
>
> DISCLAIMER
> THE FONT SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
> EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO ANY WARRANTIES OF
> MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT
> OF COPYRIGHT, PATENT, TRADEMARK, OR OTHER RIGHT. IN NO EVENT SHALL THE
> COPYRIGHT HOLDER BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY,
> INCLUDING ANY GENERAL, SPECIAL, INDIRECT, INCIDENTAL, OR CONSEQUENTIAL
> DAMAGES, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
> FROM, OUT OF THE USE OR INABILITY TO USE THE FONT SOFTWARE OR FROM
> OTHER DEALINGS IN THE FONT SOFTWARE.

## Rebuilding these files

To correct a hymn, edit its text file and run `python3 -I scripts/starter.py`. To rebuild the Bibles too, download their USFX zips from eBible.org yourself and add their paths to that command; the script downloads nothing. A changed Bible gets a new file name, and the older files stay as they are: released apps still ask for them.
