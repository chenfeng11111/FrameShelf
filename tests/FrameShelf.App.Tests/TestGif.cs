using System.IO;

namespace FrameShelf.App.Tests;

/// <summary>
/// Writes small GIF files for the animated image tests. The LZW stream is encoded with a clear code
/// before every pixel, which keeps the code width constant and produces a valid, if wasteful, file;
/// this is enough to exercise the decoder without shipping binary fixtures.
/// </summary>
internal static class TestGif
{
    /// <summary>Palette index 0 is transparent, 1 is red, 2 is green and 3 is blue.</summary>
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

        /// <summary>GIF disposal method: 1 keeps the frame, 2 restores the background.</summary>
        public int Disposal { get; init; } = 1;

        public bool Transparent { get; init; }
    }

    /// <summary>Creates a frame that fills the given area with one palette colour.</summary>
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
    /// Builds a GIF89a file. <paramref name="loopCount"/> null omits the Netscape looping extension;
    /// 0 repeats forever, any other value is the loop count stored in the file.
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
        Byte(0xF1);     // global colour table with four entries
        Byte(0);        // background colour index
        Byte(0);        // pixel aspect ratio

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
            Byte(0);    // transparent colour index
            Byte(0x00);

            Byte(0x2C);
            UInt16(frame.Left);
            UInt16(frame.Top);
            UInt16(frame.Width);
            UInt16(frame.Height);
            Byte(0x00); // no local colour table, not interlaced

            Byte(0x02); // LZW minimum code size

            var data = EncodeLzw(frame.Pixels, 2);

            for (var offset = 0; offset < data.Length; offset += 255)
            {
                var count = Math.Min(255, data.Length - offset);
                Byte(count);
                stream.Write(data, offset, count);
            }

            Byte(0x00); // block terminator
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