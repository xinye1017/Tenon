# 链接与双链

- 相对链接：[混合](mixed.md#表格)、[编码路径](images/%E7%A4%BA%E4%BE%8B%20图片.png)
- 当前文档：[跳到脚注](#脚注)
- 双链：[[mixed]]、[[mixed#代码|带别名]]、[[同名]]、[[不存在]]
- 外部：<https://example.com>、[网站](https://example.com "标题")
- 应被阻止：[脚本](javascript:alert(1))、[越界](../../Cargo.toml)、[系统文件](file:///C:/Windows/win.ini)

![[示例 图片.png]]

![远程图片](https://example.com/tracker.png)

![不存在](images/none.png)

![越界](../../../../secret.png)

## 脚注

正文引用脚注[^1]，再次引用[^长名]。

[^1]: 第一条脚注。
[^长名]: 第二条脚注，含 **格式**。
