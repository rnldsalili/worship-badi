# Notices

Worship Badi's own code is under the [MIT License](LICENSE). The texts below are not ours. They are in the public domain, with one exception for the Bible in the United Kingdom.

## King James Version

The app downloads this Bible when you ask for it; it is not in the app itself. [site/public/bibles/kjv-0be9af1f.xml.gz](site/public/bibles/kjv-0be9af1f.xml.gz) holds the King James (Authorized) Version of the Bible in the standard text of 1769: 66 books, 31,102 verses.

- **Source:** the USFX file of `eng-kjv2006` at [eBible.org](https://ebible.org/find/details.php?id=eng-kjv2006), dated 15 November 2026, "brought to you courtesy of the Crosswire Bible Society and eBible.org".
- **What we changed:** only the file format. Strong's numbers, footnotes, headings, psalm titles, the notes at the end of the letters, paragraph marks and the marks around added words are left out. The words of the verses are unchanged.
- **Rights:** public domain outside the United Kingdom.
- **In the United Kingdom** the Crown holds the right to print this translation, under letters patent that never expire. [eBible.org's copyright page](https://ebible.org/eng-kjv2006/copyright.htm) says that you need permission to print it there or to import printed copies, and that Cambridge University Press, Oxford University Press and Collins have the exclusive right to print it. We found no rule about showing it with an app. Cambridge explains [how to ask](https://www.cambridge.org/bibles/about/rights-and-permissions/).

## Hymns

[assets/starter/sample.wbservice](assets/starter/sample.wbservice) holds 17 hymns. Their words are in the public domain. Each was copied from a book printed before 1931 and checked against a scan of the page. The text files in [assets/starter/hymns/](assets/starter/hymns/) name the book, the page and the scan for every hymn. We modernized spacing and some punctuation. We added the division into slides, and the chords of *Amazing Grace*.

| Book | Hymns |
|---|---|
| [The Hymns and Hymn Writers of the Church: An Annotated Edition of The Methodist Hymnal](https://archive.org/details/hymnshymnwriters00meth) (New York: Eaton & Mains, 1911) | A Mighty Fortress; All Hail the Power of Jesus' Name; Amazing Grace; Blessed Assurance; Come, Thou Fount; Doxology; Holy, Holy, Holy; Joy to the World; Just As I Am; Rock of Ages; Silent Night; What a Friend We Have in Jesus; When I Survey the Wondrous Cross |
| [The Church Hymnary, Revised Edition](https://archive.org/details/churchhymnaryrev0000unse_u8a1) (Oxford University Press, 1929 printing) | Be Thou My Vision; Crown Him with Many Crowns |
| [Church Hymnal](https://archive.org/details/churchhymnal00menn) (Scottdale, Pennsylvania: Mennonite Publishing House, 1927) | It Is Well with My Soul |
| [Great Songs of the Church](https://archive.org/details/greatsonchur00jorg) (Louisville: Word and Work, 1921) | Nothing but the Blood |

## Rebuilding these files

To correct a hymn, edit its text file and run `python3 -I scripts/starter.py`. To rebuild the Bible too, download the USFX zip from eBible.org yourself and add its path to that command; the script downloads nothing. A changed Bible gets a new file name, and the older files stay as they are: released apps still ask for them.
