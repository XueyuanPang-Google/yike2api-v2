using System.Runtime.InteropServices;

namespace Yike2Api.Windows.Services;

/// <summary>In-process Rust core (yike2api.dll) loaded through the C ABI.</summary>
public static class NativeCore
{
    private const string Dll = "yike2api";

    [DllImport(Dll, CallingConvention = CallingConvention.Cdecl)]
    private static extern IntPtr yike2api_start([MarshalAs(UnmanagedType.LPUTF8Str)] string configJson);

    [DllImport(Dll, CallingConvention = CallingConvention.Cdecl)]
    private static extern IntPtr yike2api_stop();

    [DllImport(Dll, CallingConvention = CallingConvention.Cdecl)]
    private static extern IntPtr yike2api_status();

    [DllImport(Dll, CallingConvention = CallingConvention.Cdecl)]
    private static extern void yike2api_free(IntPtr ptr);

    private static string? Consume(IntPtr ptr)
    {
        if (ptr == IntPtr.Zero)
        {
            return null;
        }
        var text = Marshal.PtrToStringUTF8(ptr);
        yike2api_free(ptr);
        return text;
    }

    public static string? Start(string configJson) => Consume(yike2api_start(configJson));
    public static string? Stop() => Consume(yike2api_stop());
    public static string Status() => Consume(yike2api_status()) ?? "{}";
}
