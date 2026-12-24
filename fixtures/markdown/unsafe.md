# 不可信内容

<script>alert('x')</script>

<img src="https://example.com/x.png" onerror="alert(1)">

行内 <b onclick="x()">HTML</b> 显示为原文。

&lt;实体&gt; 与 \*转义\*。

```tenon-ui
{ "component": "card" }
```

```mermaid
graph TD; A-->B
```

未闭合的 **粗体 与 [链接](

```rust
未闭合的代码块
