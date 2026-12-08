/// 应用级工作模式。
///
/// 当前只有 `Offline` 可达；`Online` 为已规划能力，UI 置灰展示。
/// 不参与工程/设置序列化。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WorkMode {
    #[default]
    Offline,
    Online,
}
