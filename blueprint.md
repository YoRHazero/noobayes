这份文档是 **NOOB-SED 项目** 的最终技术执行蓝图。

它在上一版架构的基础上，**深度集成了我们讨论过的关键技术细节**（特别是内存布局、缓存优化、Memory Map 策略）。这份文档将直接指导您的代码实现。

---

# NOOB-SED 技术实现白皮书 (Technical Implementation Blueprint)

## 1. 核心数据架构 (The Data Backbone)

这是整个项目的基石。设计目标是最大化 **CSP (复合恒星族群)** 计算时的 CPU 缓存命中率，并最小化内存占用。

### 1.1 存储策略：HDF5 + Memory Mapping
*   **文件格式**: HDF5 (Hierarchical Data Format v5)。
*   **加载方式**: **必须使用 Memory Mapping (`mmap`)**。
    *   *实现*: Python 端 `h5py.File('grid.h5', 'r', libver='latest', swmr=True)` (h5py 默认对读取操作使用 mmap)。
    *   *Rust 端*: 通过 `pyo3` 接收 Python 传递的 `PyArray` (它在底层指向 mmap 的内存地址)。
    *   *理由*:
        1.  **零拷贝**: 数据不需要从磁盘复制到 RAM，由操作系统页缓存 (Page Cache) 管理。
        2.  **多进程共享**: PyMC 的 NUTS 采样通常开启多核 (e.g., 4 chains = 4 processes)。Mmap 允许这 4 个进程共享同一份物理内存中的 5GB 网格，防止内存爆炸。

### 1.2 张量布局 (Tensor Layout)
为了极致的 CSP 计算性能，网格的维度顺序至关重要。

*   **维度定义**: `(N_hden, N_Z, N_U, N_ages, N_lambda)`
    *   Layer 0 (最外层): **Hydrogen Density (Hden)** - 稀疏，不连续变化。
    *   Layer 1: **Metallicity (Z)** - 稀疏，不连续变化。
    *   Layer 2: **Ionization (U)** - 稀疏，不连续变化。
    *   Layer 3: **Age (t)** - **CSP 积分轴**。
    *   Layer 4 (最内层): **Wavelength ($\lambda$)** - **SIMD 向量化轴**。

*   **缓存优化原理 (Cache Locality)**:
    *   **CSP 计算逻辑**: $F_{CSP}(\lambda) = \sum_{t} w_t \cdot F_{SSP}(t, \lambda)$。
    *   当固定 $Z$ 和 $U$ 时，我们需要访问 `grid[z, u, :, :]`。
    *   由于 `Age` 和 `Lambda` 紧邻且 `Lambda` 在最内层（C-Contiguous），内存中这是一块连续的巨大的 2D 块。
    *   CPU 预取器 (Prefetcher) 可以高效地将后续的 Age 步长的光谱数据加载到 L1/L2 缓存中。
    *   **SIMD 优化**: `Lambda` 轴在内存中连续，允许 Rust 编译器自动向量化 (Auto-vectorization, AVX2/AVX-512) 执行加法运算。

---

## 2. 模块技术细节 (Technical Specs)

### 2.1 `noobuild` (The Builder) - 数据锻造
**核心任务**: 保证物理正确性与数据规整。

*   **输入处理**:
    *   使用 Python 生成 Jinja2 模板。
    *   使用 `ProcessPoolExecutor` 并行调度 Cloudy。
*   **Rust Harvester (收割者)**:
    *   **Rayon 并行**: `par_iter` 遍历上万个输出目录。
    *   **算法: Flux-Conserving Resampler (通量守恒重采样)**
        *   Cloudy 输出是非均匀网格，HDF5 是均匀/对数线性网格。
        *   *实现*: 累积分布差分法 (CDF Difference)。
        *   $$ E_{bin} = \int_{\lambda_1}^{\lambda_2} F_{cloudy} d\lambda = CDF(\lambda_2) - CDF(\lambda_1) $$
        *   这保证了重采样前后总能量严格一致，不会因为网格错位丢失发射线能量。
*   **元数据烘焙 (Metadata Baking)**:
    *   将 `lambda_min`, `lambda_max`, `resolution`, `parameter_bounds` 作为 **Attributes** 写入 HDF5 根节点。Inference 阶段严禁硬编码这些数字。

### 2.2 `nooband` (The Filters) - 观测管理
**核心任务**: 纯粹的数据供应。

*   **数据结构**:
    *   Python 端管理 Filter 对象。
    *   提供 `get_spline_data()` 接口，返回 `(wavelengths, transmission)` 的 Numpy 数组（零拷贝传递给 Rust）。
*   **独立性**:
    *   **不包含卷积逻辑**。只负责描述探测器的物理特性。
    *   这样设计避免了 Filter 包依赖物理常数（如红移）或深度学习框架。

### 2.3 `noobayes` (The Inference) - 推断大脑
**核心任务**: 结合物理与概率，计算梯度。

*   **Rust 计算核心 (`engine.rs`)**:
    1.  **Batch Processing**: 所有函数签名首个维度必须是 `Batch_Size`。利用 `Rayon` 对 Batch 维度并行。
    2.  **CSP 算子**:
        *   输入: `weights` [Batch, N_ages], `grid_slice` [N_ages, N_lambda].
        *   操作: 矩阵乘法 (Matrix Multiplication)。利用 `ndarray` crate 或手动 SIMD 循环。
    3.  **IGM 吸收**:
        *   在 CSP 合成后、卷积前应用。
        *   只修正 $\lambda_{rest} < 1216 \mathring{A}$ 的部分。
    4.  **稀疏卷积 (Sparse Convolution)**:
        *   **动态红移**: 不移动网格，而是移动滤波器 $T(\lambda_{grid} \times (1+z))$。
        *   **Spline 插值**: 在 `noobayes` 初始化时，将从 `nooband` 拿到的数据构建为 `CubicSpline`。
        *   **稀疏性**: 积分循环只遍历 $[\frac{\lambda_{min}^{filter}}{1+z}, \frac{\lambda_{max}^{filter}}{1+z}]$ 范围内的网格索引，跳过 90%+ 的无关波段。

*   **Const Generics 优化**:
    *   在处理参数插值（如 Z, U 插值）时，使用 Rust 的 `const N: usize` (e.g., N=2) 来展开循环，消除运行时维度检查开销。

---

## 3. 详细数据流 (Data Flow Pipeline)

```text
[离线阶段]
Source (BPASS/Cloudy) 
   |
   v
noobuild (Rust Harvester)
   |-> 解析 ASCII
   |-> Flux-Conserving Resampling (对齐波长)
   |-> 内存组装 (5GB Tensor)
   v
Disk (grid.h5) 
   [Layout: Hden, Z, U, Age, Lambda]
   [Attrs: lambda_grid, param_values]

---------------------------------------------------------

[在线阶段]
User Script
   |
   v
noobayes.SEDGrid (Python)
   |-> h5py.File(mmap=True) -> 获取 OS 内存指针
   |-> nooband.FilterSet -> 提取 (lambda, trans) 数组
   v
noobayes (Rust Context)
   |-> 接收 Grid 指针 (Zero-copy)
   |-> 接收 Filters -> 构建 Internal Splines
   v
PyMC Sampling Loop (NUTS)
   |-> Input: Theta (Mass, Age, Z, U, z_red)
   |-> Python SFH: 计算 Weights [Batch, Age]
   |-> Rust Op:
       1. Indexing: 切片 Grid[z_idx, u_idx, :, :] (连续内存块)
       2. CSP: Dot(Weights, Grid_Slice) -> Restframe Spec
       3. Physics: Apply IGM(z) & Dimming(z)
       4. Convolve: Integrate(Spec * Filter(z)) -> Photometry
   v
Output: Log-Likelihood & Gradients
```

---

## 4. 最终项目文件结构

```text
noobsed/
├── Cargo.toml                  # [Rust Workspace Root] Defines workspace.members, shared deps
├── pyproject.toml              # [Python Workspace Root] Defines uv workspace
├── uv.lock                     # [Lock] Unified Python dependency lock
├── Cargo.lock                  # [Lock] Unified Rust dependency lock
├── README.md
│
├── data/                       # [External Data]
│   ├── raw/
│   │   └── bpass/              # BPASS raw data files
│   └── manual/
│       └── bpassv2.3_manual.pdf # BPASS documentation
│
├── packages/
│   │
│   ├── noobuild/               # [Data Forge] Hybrid Package
│   │   ├── Cargo.toml          # Rust package def (cdylib)
│   │   ├── pyproject.toml      # Python package def (maturin)
│   │   ├── src/                # Rust: resampler.rs, parser.rs, lib.rs
│   │   ├── noobuild/           # Python: generator.py
│   │   └── templates/          # Jinja2: cloudy.in.j2
│   │
│   ├── nooband/                # [Data Provider] Hybrid Package
│   │   ├── Cargo.toml
│   │   ├── pyproject.toml
│   │   ├── src/                # Rust: lib.rs
│   │   └── nooband/            # Python: io.py, viz.py
│   │
│   └── noobayes/               # [Inference Engine] Hybrid Package
│       ├── Cargo.toml
│       ├── pyproject.toml
│       ├── src/                # Rust: engine.rs, convolution.rs, lib.rs
│       └── noobayes/           # Python: core.py, ops.py
├── nootbook/                   # Python: Jupyter Notebook to visualize the data and results
│
└── examples/                   # [User Validation]
    ├── data/                   # Example filters
    ├── 01_build_demo.py        # Local generation demo
    └── 02_fit_demo.py          # Injection-Recovery demo
```

## 5. 开发检查清单 (Implementation Checklist)

1.  **Grid Layout**: 确保 `noobuild` 写入和 `noobayes` 读取时，维度严格为 `(Hden, Z, U, Age, Lambda)`。
2.  **Mmap Safety**: 确保 Python 中的 `h5py` 对象生命周期长于 Rust 中的引用，防止 Segfault。
3.  **Filter Splines**: 确保在 `noobayes` 初始化时构建 Spline，而不是在采样循环中构建。
4.  **SIMD Check**: 在 Rust 中尽量使用迭代器 (`iter()`, `zip()`, `fold()`)，让 LLVM 自动优化，必要时检查汇编或使用 `wide` crate。

这份文档包含了构建一个**科研级** SED 建模软件所需的所有关键技术决策。您可以直接依照此文档开始编码。