{
  "extensions": {
    "typst": {
      "manifest": {
        "id": "typst",
        "name": "Typst",
        "version": "0.2.2",
        "schema_version": 1,
        "description": "Typst support.",
        "repository": "https://github.com/weethet/typst.zed",
        "authors": ["WeetHet <stas.ale66@gmail.com>"],
        "lib": {"kind": "Rust", "version": "0.7.0"},
        "themes": [],
        "icon_themes": [],
        "languages": ["languages/typst"],
        "grammars": {
          "typst": {
            "repository": "https://github.com/uben0/tree-sitter-typst",
            "rev": "abe60cbed7986ee475d93f816c1be287f220c5d8",
            "path": null
          }
        },
        "language_servers": {
          "tinymist": {
            "language": "Typst",
            "languages": [],
            "language_ids": {},
            "code_action_kinds": null
          }
        },
        "context_servers": {},
        "slash_commands": {},
        "snippets": null,
        "capabilities": []
      },
      "dev": false
    }
  },
  "themes": {},
  "icon_themes": {},
  "languages": {
    "Typst": {
      "extension": "typst",
      "path": "languages/typst",
      "matcher": {"path_suffixes": ["typ", "typst"], "first_line_pattern": null, "modeline_aliases": []},
      "hidden": false,
      "grammar": "typst",
      "query_files": 63
    }
  }
}
