using System.IO;

namespace FrameShelf.App.Tests;

/// <summary>
/// 为动图测试写出小型 GIF 文件。LZW 数据流在每个像素之前都会写入一个清除码，
/// 这样码宽保持恒定，生成的文件虽然浪费空间但格式合法；
/// 这足以覆盖解码器的测试，无需附带二进制测试文件。
/// </summary>
internal static class TestGif
{
    /// <summary>调色板索引 0 为透明，1 为红色，2 为绿色，3 为蓝色。</summary>
    public const byte Red = 1;

    public const byte Green = 2;

    public const byte Blue = 3;

    public sealed class Frame
    {
        public int Left { get; init; }

        public int Top { get; init; }

        public required int Width { get; init; }

        public required int Height { get; init; }

        public required byte[] Pixels { get; init; }

        public int DelayMilliseconds { get; init; } = 100;

        /// <summary>GIF 处置方式：1 保留该帧，2 恢复背景。</summary>
        public int Disposal { get; init; } = 1;

        public bool Transparent { get; init; }
    }

    /// <summary>创建一帧，用单一调色板颜色填充指定区域。</summary>
    public static Frame Solid(
        int width,
        int height,
        byte color,
        int delayMilliseconds = 100,
        int disposal = 1,
        int left = 0,
        int top = 0) => new()
    {
        Left = left,
        Top = top,
        Width = width,
        Height = height,
        Pixels = Enumerable.Repeat(color, width * height).ToArray(),
        DelayMilliseconds = delayMilliseconds,
        Disposal = disposal
    };

    /// <summary>
    /// 构造一个 GIF89a 文件。<paramref name="loopCount"/> 为 null 时省略 Netscape 循环扩展；
    /// 0 表示无限循环，其他值则是写入文件的循环次数。
    /// </summary>
    public static byte[] Create(
        int width,
        int height,
        IReadOnlyList<Frame> frames,
        int? loopCount = 0)
    {
        var stream = new MemoryStream();

        void Byte(int value) => stream.WriteByte((byte)value);
        void UInt16(int value)
        {
            Byte(value & 0xFF);
            Byte((value >> 8) & 0xFF);
        }
        void Ascii(string text)
        {
            foreach (var character in text)
            {
                Byte(character);
            }
        }

        Ascii("GIF89a");
        UInt16(width);
        UInt16(height);
        Byte(0xF1);     // 含四个表项的全局颜色表
        Byte(0);        // 背景颜色索引
        Byte(0);        // 像素宽高比

        Byte(0); Byte(0); Byte(0);
        Byte(255); Byte(0); Byte(0);
        Byte(0); Byte(255); Byte(0);
        Byte(0); Byte(0); Byte(255);

        if (loopCount is { } loops)
        {
            Byte(0x21); Byte(0xFF); Byte(0x0B);
            Ascii("NETSCAPE2.0");
            Byte(0x03); Byte(0x01);
            UInt16(loops);
            Byte(0x00);
        }

        foreach (var frame in frames)
        {
            var packed = ((frame.Disposal & 0x07) << 2) | (frame.Transparent ? 0x01 : 0);

            Byte(0x21); Byte(0xF9); Byte(0x04); Byte(packed);
            UInt16(frame.DelayMilliseconds / 10);
            Byte(0);    // 透明颜色索引
            Byte(0x00);

            Byte(0x2C);
            UInt16(frame.Left);
            UInt16(frame.Top);
            UInt16(frame.Width);
            UInt16(frame.Height);
            Byte(0x00); // 无局部颜色表，非隔行扫描

            Byte(0x02); // LZW 最小码宽

            var data = EncodeLzw(frame.Pixels, 2);

            for (var offset = 0; offset < data.Length; offset += 255)
            {
                var count = Math.Min(255, data.Length - offset);
                Byte(count);
                stream.Write(data, offset, count);
            }

            Byte(0x00); // 块终止符
        }

        Byte(0x3B);
        return stream.ToArray();
    }

    private static byte[] EncodeLzw(byte[] pixels, int minimumCodeSize)
    {
        var clear = 1 << minimumCodeSize;
        var end = clear + 1;
        var codeWidth = minimumCodeSize + 1;
        var bytes = new List<byte>();
        var pending = 0;
        var pendingBits = 0;

        void WriteCode(int code)
        {
            pending |= code << pendingBits;
            pendingBits += codeWidth;

            while (pendingBits >= 8)
            {
                bytes.Add((byte)(pending & 0xFF));
                pending >>= 8;
                pendingBits -= 8;
            }
        }

        WriteCode(clear);

        foreach (var pixel in pixels)
        {
            WriteCode(pixel);
            WriteCode(clear);
        }

        WriteCode(end);

        if (pendingBits > 0)
        {
            bytes.Add((byte)(pending & 0xFF));
        }

        return bytes.ToArray();
    }
}