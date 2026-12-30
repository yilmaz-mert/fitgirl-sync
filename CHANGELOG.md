# Changelog

## 0.4.0

The next `sync` reads the whole archive again, once. `changes` then holds about 7100 records with `reason` `parser`.

- New in `list`: `installed_size` and `installed_size_mb`, the disk space after the installation. The number is the largest value of the line, unlike the other sizes.
- New in the progress of `sync`: `games`, the number of repacks in the database so far.
- `name` no longer begins with parts of the repack number or a badge ("644 Fallout: London"), holds words that are struck out, or ends in the middle ("Syberia 3:"). `repack_no` is complete where every digit has its own colour.
- `version` is `null` for notes such as "CRACKED!", and follows the title or the torrent where the text of the post is behind.
- `original_size_mb` and `repack_size_mb` no longer follow typing errors: "27.9.2 GB" is `null`, and "664 GB" for a game of 1.3 GB is 664 MB.

`schema_version` stays 1.

## 0.3.0

- `magnets` gives the `position` of every link on its page and lists the links in that order.
- `sync` writes its progress as JSON to stderr.

## 0.2.0

- New command `magnets`: every magnet link with its repack.

## 0.1.0

- First version.
