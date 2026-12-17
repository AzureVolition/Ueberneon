# 桌面右键菜单审查

基线 ee38b0d。并行审查至 87dc571（01af551、1474e9d、e626183、f7258bd、87dc571），随后双轴复核 2de90d8。范围为 git diff ee38b0d...2de90d8。源码路径相对 apps/desktop/src/app/。

## Standards

Blocker 0，concern 2，其中 1 项已解决。

- docs/product/capabilities-spec.md:183 要求按面板避让。初版只限制左上角，极矮面板可能越界。2de90d8 在 reading/view.rs:754–782 限制可用宽高并允许滚动，shell/overlay.rs:44、76 防止行被压缩。增量审查通过。
- 可维护性建议。reading/view.rs:712、791、871 以 quote-selection 同时标识控件、选择文案和分派操作。保留现有标识以兼容常驻条，后续若扩充动作可考虑用枚举集中生成显示文案和动作 ID。

docs/capabilities.md:144 按 AGENTS.md 和 ADR-0001 记录为半通，保留人工验收门槛。

## Spec

Blocker 0，concern 1，与 Standards 的第一项重合，已解决。

- 通过 git show 与 rg 逐项核对变更文档的基线断言。ee38b0d 下三个入口为 knowledge.rs:275–281、history.rs:269–298、reading/view.rs:652。原样式见 pages/knowledge.rs:252、279–285，shell/navigation.rs:130、165–195，shell/overlay.rs:91–94，reading/view.rs:705–714、749–793。两个宿主共用阅读面板见 shell/reader.rs:4、73，浮层色见 theme.rs:190–191。B 版原型在独立分支提交 a6a1de9。
- reader_pane.rs:649–659 的测量调整用于落实面板边界要求。ui_tests.rs:7588–7633 覆盖右下角留白、缩窗和纵向滚动至最后一项。极窄面板的横向滚动未单独验证。深浅主题与长标题需用户目视。

## 验证

桌面包格式、编译、Clippy、测试通过。395 项通过，4 项忽略。Clippy 有警告。crapper、dryer、mutator 未安装，三项未验证。未截图。

结论：Standards 与 Spec 均通过，无 blocker，保留一项非阻塞的动作标识建议。
