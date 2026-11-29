Local MIT-licensed fork of vt100 0.16.2. Upstream copyright and LICENSE retained.
Changes: extended grapheme clusters (ZWJ, regional indicators, modifiers and VS16),
bounded 256-byte cell strings instead of the upstream 22-byte cell limit, and
history_rows() for stable selection/search coordinates. Rendering still depends
on installed font glyphs. AstraTerm's shaping.rs separately handles shaped emoji
runs and COLR v0 color layers; those are not changes to this parser library.
