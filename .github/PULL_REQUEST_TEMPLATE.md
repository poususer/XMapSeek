## 改动说明

<!-- 这个 PR 解决什么问题，为什么现在需要它？ -->

## 实现要点

<!-- 列出关键取舍、行为变化与失败/降级路径。 -->

## 关联 Issue

<!-- 例如：Closes #123；没有关联 Issue 可以写“无”。 -->

## 验证

按改动范围勾选，并在下方记录实际命令与结果。

- [ ] `npm run typecheck`
- [ ] `npm run test -- --run`
- [ ] `npm run build`
- [ ] `cargo fmt --manifest-path src-tauri/Cargo.toml -- --check`
- [ ] `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`
- [ ] `cargo test --manifest-path src-tauri/Cargo.toml`
- [ ] `gitleaks dir --no-banner`
- [ ] `gitleaks git --no-banner`

实际结果：

```text
请粘贴关键命令与结果；不要粘贴包含真实路径、节点内容或凭据的日志。
```

## 界面证据

<!-- 涉及界面或交互时必填。使用 Mock 语料的前后截图，并删除临时截图脚本与缓存。 -->

- [ ] 截图基于仓库 Mock 语料，不含真实笔记、个人路径或用户数据
- [ ] 已检查默认尺寸与窄屏无溢出、遮挡或控制台报错
- [ ] 未使用裸原生控件，或已说明必须使用原生控件的原因

## 风险与回滚

<!-- 兼容性、迁移、性能、外部服务或用户数据风险；没有则写“无”。 -->

## 隐私与安全自检

- [ ] 未提交真实凭据、令牌、Cookie、`.env` 或私钥
- [ ] 未提交真实 `.xmind`、节点正文、个人目录或未脱敏日志
- [ ] 新增联网行为有明确触发条件、授权路径与撤销行为
- [ ] 新增存储字段说明了敏感级别与生命周期
