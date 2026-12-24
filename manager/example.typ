#set page(paper: "a4", margin: 22mm)
#set text(lang: "ja", font: ("Yu Mincho", "Meiryo", "Libertinus Serif"), size: 11pt)
#set heading(numbering: "1.")
#let accent = rgb("#146257")
#show heading: set text(fill: accent)
#text(size: 23pt, weight: "bold")[温度と反応速度]

= モデル
温度 $T$ と速度定数 $k$ の関係をアレニウスの式で表します。
$ k = A exp(- E_a / (R T)) $

= 実験メモ
表の値は例です。0.121 を書き換えると、保存前にプレビューに反映されます。

#table(
  columns: (1fr, 1fr, 1fr),
  inset: 10pt, stroke: 0.5pt + rgb("#d3e4e1"),
  fill: (_, row) => if row == 0 { rgb("#e1f4f0") },
  [試料], [温度 (K)], [速度定数 ($"s"^(-1)$)],
  [A], [298], [0.121],
  [B], [308], [0.198],
)

#pagebreak()
= 考察
この段落をプレビュー上でクリックすると、対応する原稿に移動できます。
Follow をオフにすると、参照中のページを保ちながら原稿を編集できます。
