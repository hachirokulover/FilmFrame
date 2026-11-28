# FilmFrame · 胶片扫描工作台

<img src="assets/filmframe.png" width="96" height="96" alt="FilmFrame 胶片图标">

FilmFrame 将一张扫描文件中的单幅胶片转换为正片，自动找边、拉正并批量导出。Windows x64 版解压后双击 `FilmFrame.exe` 即可运行，使用支持 Vulkan 或 Direct3D 12 的硬件显卡。界面使用系统中文字体。

发布说明的纯文本版见 [Readme.txt](Readme.txt)。

## 桌面操作

1. 选择「添加扫描」或「添加文件夹」，也可把文件拖进窗口。相机 RAW 可与 TIFF、PNG、JPEG 混合导入。RAW 自动按线性 RGB 处理。线性 TIFF 或 PNG 可在「转换 → TIFF / PNG / JPEG 编码」选择「线性 RGB」。对于已经转换好的正片，在「扫描类型」选「已反相 / 正片」。
2. 在「转换」选择扫描类型、去色罩算法和胶片预设。默认自动区分黑白和彩色负片。需要手动校准片基时，单击「拾取片基」，再在原始预览中点一块未曝光、无文字、无齿孔的片基。
3. 在「调色」调整曲线、曝光、亮度、对比度、高调、暗调、白色、黑色、辉光、褪色、饱和度、锐化、柔化高光与暗部、白场与黑场剪切，以及全局、中间调、高光、阴影的色温和色调。可用「并排对照」观察效果。
4. 在「裁切」查看片边置信度、实测比例、原始倾角与输出尺寸。默认每边向内缩进 0.75%。需要微调时选择「拖动四角」。指定画幅时会居中裁至目标比例并保留横竖方向。
5. 在预览栏点击「左转 90°」或「右转 90°」调整当前照片的方向。用「+」「−」或滚轮缩放，按住鼠标左键拖动图像平移，点击「适应窗口」恢复整图。放大后仍可拖动裁切角点和拾取片基。
6. 选 TIFF 16 位、PNG 16 位或 JPEG 8 位，点击「批量导出」并选目标文件夹。共享转换和调色参数应用于队列，手动四角、片基取样和旋转角度按张保留在当前会话。导出按每张图的旋转方向保存全尺寸结果，缩放和平移用于预览。源文件保留，输出重名时自动加序号，单张失败后继续处理其他文件。

「参数」菜单可保存和载入共享参数 JSON。批量导出使用点击时的参数。停止批处理会等当前一张写完。

## 去色罩与胶片预设

| 方案 | 处理方式 |
| --- | --- |
| Negadoctor · 模拟相纸 | 按 RGB 片基归一化透射数据，转换到对数光学密度，再用指数曲线与相纸调性曲线生成正片 |
| 对数密度 · 通用 | 在片基归一化后的密度域校准黑白点，使用线性密度映射 |
| 线性反相 · 通用 | 在透射域按通道归一化、反相，再调整黑白点 |

默认方案参考 darktable 的 Negadoctor/Cineon 密度模型，着色器独立实现，并加入自动片基估计和逐帧分位数校准。GitHub 仓库在本次查阅时约 **1.35 万 Star**。调研也对照了 RawTherapee 的 Film Negative，仓库约 **4,300 Star**。[darktable GitHub](https://github.com/darktable-org/darktable) · [Negadoctor 手册](https://docs.darktable.org/usermanual/5.6/en/module-reference/processing-modules/negadoctor/) · [Negadoctor 源码](https://github.com/darktable-org/darktable/blob/master/src/iop/negadoctor.c) · [RawTherapee GitHub](https://github.com/RawTherapee/RawTherapee) · [RawTherapee Film Negative 开发记录](https://github.com/RawTherapee/RawTherapee/discussions/6331)

内置 Kodak Portra 160、Portra 400、Gold 200、Ektar 100、UltraMax 400、Fujifilm 400、CineStill 800T。内置值是经验起点。需要匹配自己的扫描仪、背光和冲洗条件时，可导入同批片基实测值。解压包中的 `examples/film-profile.json` 给出格式。

- `base_linear_rgb` 是未曝光片基在线性 RGB 中的三个绝对值，范围 0.0001–1。
- `density_gain` 是各通道的密度增益，范围 0.25–4。可以省略，默认 `[1, 1, 1]`。
- 手动片基取样优先于预设片基。应用到整批时可导入自定义预设，并保持同一卷的扫描曝光和背光设置一致。

## 命令行

```powershell
.\FilmFrame.exe batch "D:\scans" --output "D:\positives" --format tiff16 --report "D:\filmframe-report.json"
.\FilmFrame.exe batch "D:\scans\copy.ARW" -o "D:\positives" --format tiff16
.\FilmFrame.exe batch "D:\scans" -o "D:\positives" --stock portra400 --method negadoctor
.\FilmFrame.exe batch "D:\scan.tiff" -o "D:\positives" --linear-input --profile ".\examples\film-profile.json"
.\FilmFrame.exe batch "D:\positive.png" -o "D:\cropped" --film positive --format png16
.\FilmFrame.exe batch "D:\scans" -o "D:\positives" --rotate 90
.\FilmFrame.exe batch --help
```

文件夹默认处理第一层。加 `--recursive` 读取子文件夹。用 `--settings` 载入桌面版保存的共享参数。`--linear-input` 设置 TIFF、PNG 和 JPEG 的输入编码。`--rotate` 对本批导出统一应用 0、90、180 或 270 度顺时针旋转。报告记录文件类型、实际输入编码、负片类型、片基来源、四角坐标、原始倾角、实测比例、输出旋转角度和尺寸，以及失败原因。四角坐标从左上起顺时针，按应用 EXIF 方向后、手动旋转前的图像归一化。任何一张失败时命令返回非零退出码，成功文件仍然可用。

## 相机 RAW

可导入 Sony ARW/SR2/SRF、Adobe DNG、Canon CR2/CR3/CRW、Nikon NEF/NRW、Fujifilm RAF、Panasonic/Leica RW2/RWL、Olympus ORF、Pentax PEF、Samsung SRW、Hasselblad 3FR/FFF、Phase One IIQ 和 Sigma X3F。具体可解码的机型和压缩方式取决于 FlashRaw。 [FlashRaw 格式说明](https://github.com/ybouane/flashraw/blob/main/docs/formats.md)

FilmFrame 直接解码传感器数据，应用黑白电平、去马赛克、相机方向及线性 RGB 转换，再交给同一套 GPU 去色罩、调色和裁切流程。相机色彩矩阵支持时使用日光白平衡。遇到无法解码的 RAW 会报告原因并继续队列。

## 构建和适用范围

- 在 Windows 10 或 11 上可用 Rust 1.88 或更新版本及相应的 Windows 链接和资源编译工具构建。源码根目录运行 `cargo build --locked --release`，可执行文件位于 `target/release`。裁切回归测试使用 `cargo test --locked`。
- CPU 负责解码、缩略图统计和片边拟合。wgpu/WGSL 在硬件 GPU 上负责透视校正、双线性重采样、反相、调色和原始预览纹理渲染。全尺寸导出按条带读取 GPU 输出。
- 每文件处理一帧。画幅按长短边比例推断，比例相近的规格会并列显示，例如 135 / 6×9、645 / 6×8、6×7 / 4×5。片边证据不足时回退到整张扫描，可用手动四角修正。拉正以片边为准。
- 导出为 sRGB 像素。整条胶片的多帧分割、ICC 工作流与扫描仪控制需要在上游完成。单边长度受显卡纹理限制，程序上限为 16,384 像素和 1.25 亿总像素。
