# CANoe ASC 多总线文件导入设计

> 版本：1.0 · 状态：**完整范围方案及任务分解，尚未实现**
> 范围：读取 CANoe 导出的 ASC 文件，支持所选 CANoe 版本中记录的全部总线报文和事件类型。

## 1. 目标与范围

CanScope 应能导入同一 ASC 文件中的混合车载网络数据，而不是只接受 CAN/CAN FD 帧。支持对象包括文件头和测量事件、CANoe ASC 格式文档定义的总线报文/错误/状态记录，以及同文件内不同总线和通道的交错记录。

“全部支持”的可验收定义是：对任务 ASC-01 确认的 CANoe 版本与导出配置，逐项支持该版本 ASC 格式文档中定义、且由 CANoe ASC 导出器实际产生的总线帧和事件记录。支持矩阵需附来源和样例，不把某个 CANoe 版本的行为推断为所有未来版本的保证。

当前核心代码已有 `BusType` 的 CAN、LIN、FlexRay、MOST、Ethernet 等枚举，但 ASC 解析结果和 `CanFrameStream` 都是 CAN 专用。本设计将导入结果推广为多总线 trace 记录；CAN/CAN FD 继续使用 `CanFrame`，其他总线使用各自类型，不伪装成 CAN。

### 1.1 本设计包含

- ASC 头部、测量开始/结束、TriggerBlock 和其他文档定义的控制/状态事件。
- 一个文件内多总线、多通道、不同帧/事件类型混合及按时间顺序回放。
- CAN、CAN FD、LIN、FlexRay、MOST、Ethernet 及 ASC-01 确认的其他类型。
- 大文件磁盘索引、Trace 展示、通用时间/总线/通道过滤、诊断和未识别行报告。
- 既有 CAN DBC 解码只作用于 CAN/CAN FD 帧；其他总线的数据库/协议解码另按相应需求实现。

### 1.2 非目标

- 解析 CANoe 工程、数据库、配置、CAPL 脚本或在线连接接口。
- 将 LIN/FlexRay/Ethernet/MOST 数据转换为 `CanFrame`。
- 在本设计中实现所有总线的协议级信号解码、诊断解码或网络拓扑编辑器。
- 解析任意未来 CANoe 版本的未公开扩展而不提供格式版本/兼容性提示。
- 将 ZLG USB CANFD 200U 变成 LIN 或其他总线硬件；它仍只属于独立的 CAN/CAN FD 硬件适配器。

## 2. `CDC_VHR.asc` 诊断结论

文件前部包含标准 ASC 风格头部信息，但记录行不是当前 CanScope 支持的 CAN/CAN FD 语法：

```text
Begin TriggerBlock Mon Dec 7 22:21:54.816 PM 2026
0.000000 Start of measurement
0.000000 L17 1A Rx 8 00 50 32 00 00 00 00 00 checksum = 00
```

当前解析器存在两层不兼容：

1. 它大小写敏感地匹配 `Begin Triggerblock`，不会识别样例中的 `Begin TriggerBlock`。
2. 没识别 TriggerBlock 后，第一条以数字开头的 `Start of measurement` 被当成帧行，因格式不符而使索引构建失败。即使只修正标记大小写，测量事件仍不能作为 CAN 帧解析。
3. 后续 `L17 1A Rx 8 ... checksum = 00` 行具有通道标识、帧 ID、方向、长度、数据和 checksum 字段；它不符合现有 `timestamp numeric-channel CAN-ID Rx/Tx d/r DLC data` 语法。仅凭前缀不能断定其总线类型，必须先由 ASC-01 对照 CANoe 格式文档确认，再分派到对应 parser；不能仅放宽 CAN parser 的校验。

实现时用该文件作为实际回归样本之一，但不扫描/硬编码该 213 MB 文件的固定行数或固定头部偏移。

## 3. 数据模型

### 3.1 通用 trace 记录

新增平台无关的 `TraceRecord` 流模型；具体 Rust 字段由 ASC-02 定稿：

- `sequence`：源文件顺序号，用于相同时间戳时稳定排序。
- `timestamp`：源文件相对时间（秒）。
- `channel`：保留原始总线类型及通道标识；不能假定都是数字或从 1 开始。
- `record`：类型化总线帧、设备/总线事件、测量标记，或可诊断的原始记录。
- `source_location`：原始行号；必要时保留原始文本供诊断/重现。

记录类型采用可扩展枚举，而不是把所有总线字段堆进一个 CAN 结构：

```text
TraceRecord
├── Frame
│   ├── Can(CanFrame)
│   ├── Lin(LinFrame)
│   ├── FlexRay(FlexRayFrame)
│   ├── Ethernet(EthernetFrame)
│   ├── Most(MostFrame)
│   └── Other(ProtocolFrame)
├── Event(MeasurementEvent | BusStatus | ErrorEvent | ...)
└── Raw(UnknownAscRecord)
```

ASC-01 若发现更多正式支持的总线类型，必须为每类定义类型化模型；不得把类型信息仅存放在不可查询的文本字段里。未知扩展行仍可保存为 `Raw` 并报告，不能静默丢弃。

### 3.2 CAN 兼容性与解码

- 现有 `CanFrame` 保持 CAN/CAN FD 语义及 DBC 解码入口。
- 多总线回放使用 `TraceRecordStream` 或等价通用接口；可提供 CAN-only 视图适配器，保证 DBC、CAN 图表和只处理 CAN 的功能不必解析非 CAN 记录。
- 通用 trace 的 `bus_type` 和 `channel` 属于每条记录；不能用单一 `StreamMetadata.bus_type` 表示混合总线文件。
- J1939 等运行在 CAN 帧之上的协议仍保留为 CAN 帧；其协议级解析独立于 ASC 的总线记录解析。

## 4. 解析流程

### 4.1 文件与头部

1. 按文件扩展名和显式导入选项选择 ASC 解析器；不把任意非 CSV 文件默认当作有效 ASC。
2. 逐行流式读取，维护头部/测量块状态；头部标记按格式定义做大小写归一化。
3. 识别 `date`、`base`、`internal events logged`、注释、`Begin TriggerBlock`、`End TriggerBlock`、`Start of measurement` 等记录；这些是元数据/事件，不是报文。
4. 数据起点由记录语法及上下文确定，不要求固定行号。允许有无 TriggerBlock 的已记录文件变体，具体规则由 ASC-01 格式矩阵确定。
5. 解析日期时保留源文本及 AM/PM 等时区/时间信息；归一化不得因 12/24 小时解释丢失绝对时间信息。

### 4.2 总线记录识别

- 对每行先做轻量词法拆分，再按记录前缀/上下文分派到对应协议 parser。
- 每个协议 parser 独立校验字段数量、ID/长度/数据范围、方向、时间戳和协议标记。
- 维持源文件顺序；回放排序键为 `(timestamp, sequence)`，相同时间戳不重排。
- `L17` 等文字通道标识原样保留，并在文件 metadata 中映射到内部 channel key；不通过 `parse::<u8>()` 强制转数字。
- 识别 CANoe 的错误帧、总线统计、状态变更和事件时，写入各自的类型，不能伪装成普通数据帧。

### 4.3 错误与未识别记录

- 可识别的测量/控制事件正常解析；不因 `Start of measurement` 或 TriggerBlock 大小写不同拒绝整个文件。
- 未知的扩展记录保存为 `Raw`，导入结果汇总未知类型数量、示例行和行号范围，允许用户继续查看已识别数据。
- 符合已知类型前缀但字段损坏的记录，写入结构化诊断并标明该记录未导入；文件不能显示为无警告的完整成功。
- 文件不可读、关键头部矛盾、索引/磁盘失败等致命错误仍显式终止导入。
- 默认不弹出逐行错误对话框；在导入摘要和诊断面板中提供可筛选的计数与行号。是否增加严格模式由后续 UX 任务决定。

## 5. 索引、回放与 UI

### 5.1 大文件索引

- 继续使用磁盘索引，避免将完整记录集放入内存；索引从“CAN frames”扩展为带 record type、timestamp、sequence、bus/channel key 和类型化 payload 的记录。
- schema version 变化使旧 CAN-only 索引失效并可安全重建；不能把旧版索引误当成已解析的多总线索引。
- SQLite 查询必须支持时间范围、记录类型、总线和通道筛选；协议特有字段按需求建索引，避免将 payload 全量读入 UI。
- 索引与源文件关联时继续校验源文件大小/修改时间；导入中断不得留下可被误用的半成品索引。

### 5.2 回放和 Trace

- 同一时间轴播放所有识别的总线帧和事件；播放/暂停/Seek/步进按通用时间戳与 sequence 工作。
- 报文表以通用记录行展示类型、通道、时间、方向、标识符、长度和数据；非 CAN 协议显示其原生字段，不展示虚假的 CAN ID/DLC。
- 详情面板按协议类型显示校验和、错误字段、状态、原始记录及数据字节。
- 通用过滤支持时间、总线类型、通道、记录类别；协议专属 ID/字段过滤仅在该记录类型适用时显示。
- DBC 信号解码只对 CAN/CAN FD 记录执行；非 CAN 行不进入 DBC 解码，也不能因没有 DBC 而被过滤掉。

### 5.3 现有功能边界

- 已有 `CanFrame` 消费者通过 CAN-only 适配视图继续工作；新通用接口逐步迁移 Trace、播放列表、查询与缓存。
- CSV 当前仍是 CAN 表头格式，本设计不自动扩展 CSV 为多总线容器。
- ZLG/PCAN/SocketCAN 实时 adapter 的输出类型与文件输入统一到通用 trace 记录；硬件能力仍由各 adapter 描述，不将文件格式事件当成硬件能力。

## 6. 兼容与性能验收

### 6.1 功能验收

- `CDC_VHR.asc` 不再因 `Begin TriggerBlock` 大小写或 `Start of measurement` 失败；`L17` 等记录被分派到正确的协议 parser。
- 混合 CAN/CAN FD/LIN 及 ASC-01 清单内所有总线类型的帧/事件均保留类型、通道、方向、字段和时间顺序。
- 未知记录出现在导入摘要/诊断中；已知格式损坏的记录有行号及原因。
- 同一文件回放时，各总线记录按 `(timestamp, sequence)` 稳定排序；协议特定细节可在 Trace 详情查看。
- CAN DBC 解码与现有 ASC CAN 文件行为不回归；LIN 等非 CAN 数据不会被错误当作 CAN 解码。
- 旧索引、旧工程和已有 ASC 示例可安全迁移/重建索引。

### 6.2 性能验收

- 保留当前 ASC 大文件性能指标，使用多总线样例分别度量导入时间、索引大小、内存、分页和回放 tick。
- 性能样例须包含真实协议分布、事件行和混合通道，不能只用合成 CAN 行证明多总线性能。
- 报告已解析、未知保留、损坏跳过的记录数；性能达标不能以静默丢行换取。

## 7. 任务分解

以下为完整交付拆分；ASC-01 是范围确认和协议清单前置，其余协议解析任务须按该清单覆盖全部受支持 CANoe ASC 记录族。

| ID | 任务 | 依赖 | 交付与完成条件 |
|---|---|---|---|
| ASC-01 | 建立 CANoe ASC 版本/总线/事件清单 | 无 | 依据 CANoe ASC 文档及用户代表性文件，列出受支持版本、头部/控制记录、每类总线帧/错误/状态语法、字段和样例；有来源链接和覆盖矩阵。 |
| ASC-02 | 设计通用 TraceRecord 模型 | ASC-01 | 类型化 CAN/LIN/FlexRay/Ethernet/MOST 记录及其余清单类型；定义 channel key、事件、原始未知记录、来源行号及序列顺序。 |
| ASC-03 | 扩展流与查询接口 | ASC-02 | 通用 stream/query 支持混合类型；CAN-only adapter 保持 DBC/CAN-only 业务兼容。 |
| ASC-04 | 实现 ASC 头部/块/事件解析 | ASC-01、ASC-02 | 标记大小写、TriggerBlock 有无、Start/End of measurement、注释、时间格式及元数据覆盖测试；无固定起始行假设。 |
| ASC-05 | 迁移 CAN/CAN FD 与错误帧 parser | ASC-02、ASC-04 | 既有 CAN/FD/错误帧样例全部通过；字段与错误语义保持，支持混合文件分派。 |
| ASC-06 | 实现 LIN 记录 parser | ASC-01、ASC-02、ASC-04 | 支持清单中 LIN 帧、方向、长度、checksum 及 LIN 事件；若 ASC-01 确认 `CDC_VHR.asc` 中的 L-channel 行属于 LIN，需为该语法添加字段级测试。 |
| ASC-07 | 实现 FlexRay 记录 parser | ASC-01、ASC-02、ASC-04 | 覆盖清单中 FlexRay 帧头、通道、slot/cycle、payload 和状态/error 记录。 |
| ASC-08 | 实现 Ethernet 记录 parser | ASC-01、ASC-02、ASC-04 | 覆盖清单中 Ethernet 帧/包、方向、端点/长度/payload 和相关事件。 |
| ASC-09 | 实现 MOST 及 ASC-01 清单剩余协议 parser | ASC-01、ASC-02、ASC-04 | 每个剩余记录族有类型化模型、解析器和代表性样例；ASC-01 清单无未分配项。若清单发现多个独立协议族，拆成独立子任务后再执行。 |
| ASC-10 | 实现未知记录和导入诊断 | ASC-02、ASC-04 | 未知扩展行保存为 Raw；已知坏行/未知类型计数、行号和原因显示在导入摘要，错误策略有测试。 |
| ASC-11 | 重构多总线 SQLite 索引 | ASC-02、ASC-03、ASC-05 至 ASC-10 | 新 schema 可分页/查询混合记录；旧 schema 自动安全失效重建；大文件索引中断与复用正确。 |
| ASC-12 | 泛化播放与时间轴排序 | ASC-03、ASC-11 | 混合记录按 timestamp/sequence 稳定播放；Seek、step、playlist 和现有 CAN 回放回归通过。 |
| ASC-13 | 泛化 Trace 表与详情面板 | ASC-02、ASC-03、ASC-11 | 协议相关列按类型显示；CAN、LIN、FlexRay、Ethernet、MOST 详情不互相误用字段；未知行可查原文。 |
| ASC-14 | 实现多总线过滤/统计查询 | ASC-11、ASC-13 | 时间/总线/通道/类型过滤正确；CAN ID/DBC 条件仅作用于 CAN；统计按 bus type/channel 分开。 |
| ASC-15 | 接入 CAN DBC 解码适配 | ASC-03、ASC-12、ASC-13 | 仅 CAN/CAN FD 帧参与 DBC 解码；多总线文件的非 CAN 记录不丢失且不显示虚假解码值。 |
| ASC-16 | 多总线大文件性能与资源控制 | ASC-11 至 ASC-15 | 用代表性混合日志测量索引时间、分页、内存和回放；报告丢弃/Raw 计数，无无限缓存。 |
| ASC-17 | 完成 CANoe 样例集端到端验收 | ASC-01 至 ASC-16 | 覆盖 CDC_VHR.asc 和矩阵中的每种协议/事件、混合回放、错误诊断、CAN DBC、旧文件/旧索引及性能验收；测试记录留档。 |

### 7.1 依赖顺序

- **先定范围**：ASC-01 → ASC-02 → ASC-03/04。
- **协议解析可并行**：ASC-05 至 ASC-09 在 ASC-02/04 完成后并行；ASC-01 清单中额外协议需拆为同等验收的 parser 子任务。
- **落盘与 UI**：协议类型稳定后实施 ASC-10/11；播放、Trace、过滤和 DBC 适配依赖新索引和 stream contract。
- **最终验收**：性能任务必须使用多总线真实样例；ASC-17 等所有协议清单项完成后才通过。

## 8. 关联文档

- [总体需求](REQUIREMENTS.md)：F01 ASC 文件加载。
- [核心帧/数据流类型](../../crates/canscope-core/src/lib.rs)：当前 CAN 专用 `CanFrame`、`BusType` 和 `CanFrameStream`。
- [当前 ASC parser](../../crates/canscope-parser/src/asc.rs)：现有 CAN/CAN FD 单总线记录语法与 SQLite 索引实现。
- [工作模式设计](work-mode-detailed-design.md)：离线/在线模式边界；本设计属于离线文件导入，不等同于硬件接入。
