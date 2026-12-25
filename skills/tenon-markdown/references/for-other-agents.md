# 交给其他 Agent 的说明

把下面一段发给不能读取本 Skill 的 Agent，得到的 Markdown 可以粘贴到 Tenon 的试验区。

> 请用普通 Markdown 回答，先用一句话说明结论。如果有两到四个对象需要按相同维度比较，可另起一个语言为 `tenon-ui` 的完整代码围栏。围栏内仅放符合以下样式的 JSON，替换标题、列名和行内容，不添加其他字段。每行单元格数量必须等于列数。资料不足时保留文字并指出缺少什么。不要输出脚本或 HTML。
>
> `{"version":1,"type":"compare","title":"比较主题","columns":["方案甲","方案乙"],"rows":[{"label":"比较维度","cells":["甲的表现","乙的表现"]}]}`

需要其他组件时，把最后一行换成 `examples/` 中对应文件的 JSON，并附上 `components.md` 或 `stepper.md` 中该组件的约束。
