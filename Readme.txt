FilmFrame
胶片扫描工作台
================

FilmFrame 用于处理胶片扫描和相机翻拍文件。它可以将负片反相成正片，去除彩色负片的色罩，自动找边、拉正，并批量导出全尺寸照片。桌面界面和命令行共用同一套 GPU 图像处理流程。

主要功能
--------

- 导入 Sony ARW、Adobe DNG、Canon CR2/CR3、Nikon NEF/NRW、Fujifilm RAF 等相机 RAW，以及 TIFF、PNG、JPEG。RAW 兼容性取决于机型和压缩方式。
- 自动区分彩色和黑白负片。彩色负片可选择去色罩算法、胶片预设、自定义片基，或直接在原片上取样。
- 调整曝光、曲线、白平衡及高光和暗部。支持原片与正片并排查看、逐张旋转、滚轮缩放和拖拽平移。
- 自动找片边并拉正，也可以手动拖动裁切四角。导出使用每张照片的裁切结果和旋转角度。
- 批量导出 16 位 TIFF、16 位 PNG 或 JPEG。导出时保留源文件，遇到同名文件自动增加序号。

在 Windows 上运行
------------------

Windows x64 发布包解压后，双击 FilmFrame.exe。需要 Windows 10 或 11，以及支持 Vulkan 或 Direct3D 12 的硬件显卡和驱动。

1. 点击「添加扫描」或「添加文件夹」，也可以把扫描文件直接拖入窗口。
2. 在「转换」选择负片类型、算法和胶片预设。已经反相的文件可选择「已反相 / 正片」。
3. 在「调色」和「裁切」检查预览。片边证据不足时，程序保留整幅，可手动指定四角。
4. 选好导出格式，点击「批量导出」并选择目标目录。

每个文件处理一帧。画幅按实际比例推断，135 和 6×9 等比例相同的画幅会显示为候选规格。

命令行示例
----------

  .\FilmFrame.exe batch ".\scans" -o ".\exports" --format tiff16
  .\FilmFrame.exe batch --help

从源码构建
----------

在项目根目录执行 cargo build --locked --release。

需要 Rust 1.88 或更新版本，以及对应的 Windows 链接和资源编译工具。使用 MSVC 工具链时可安装 Visual Studio Build Tools 的「使用 C++ 的桌面开发」和 Windows SDK。构建后的程序位于 target\release\filmframe.exe。

项目首页的 README.md 提供完整设置、RAW 格式和命令行选项。

致谢
----

RAW 解码由 FlashRaw 提供。
https://github.com/ybouane/flashraw

默认模拟相纸方案参考 darktable 的 Negadoctor 密度模型。
https://github.com/darktable-org/darktable
