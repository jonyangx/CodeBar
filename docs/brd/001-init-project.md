1.使用rust语言构建项目框架。可以运行在linux上
2.使用rust语言构建一个轻量级的webserver，接受客户端claude cli /pi agent cli 通过hooks方式http+jsoan方式push本地session 以及处理的日志消息
3.接受消息协议参考项目 ~/opensource/cc-island/src-tauri/src/hook_handler.rs
4.通过浏览器访问web server可以分session展示每个session下的所有处理事件信息，使用气泡方式展示，如何碰到askUserquesion等需要用户确认事件时，http请求等待，页面用卡片方式渲染展示，用户确认后继续http请求
剩余处理流程处理，注意超时时间可以放长到分钟级别。
5.session在5分钟没有收到实践后变灰，8分钟后就从页面上删除。
6.编译项目为二进制可执行文件，编写启动/停止/重启脚本。
6.更新readme.md使用说明。

