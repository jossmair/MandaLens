# Convert the ESPCN checkpoint from the ONNX Model Zoo to the native CPU tensor layout.
param(
    [string]$InputModel = "$PSScriptRoot/../assets/models/espcn-x3.onnx",
    [string]$OutputModel = "$PSScriptRoot/../assets/models/espcn-x3.f32"
)
$ErrorActionPreference = 'Stop'
if ((Get-FileHash -Algorithm SHA256 -LiteralPath $InputModel).Hash -ne '85F36FF88CC504A24AF5E0602148BC56A8AA09A58ECA8C0DA2756F3E8186035E') {
    throw 'Unexpected ESPCN checkpoint.'
}
Add-Type -TypeDefinition @"
using System;
using System.IO;
using System.Linq;
using System.Text;
using System.Collections.Generic;

public static class EspcnWeights {
    private static int ReadNumber(byte[] data, ref int at) {
        int result = 0;
        for (int shift = 0; shift < 32; shift += 7) {
            int next = data[at++];
            result |= (next & 127) << shift;
            if ((next & 128) == 0) return result;
        }
        throw new InvalidDataException("Invalid protobuf number");
    }

    private static List<(int Id, byte[] Bytes)> Fields(byte[] data) {
        var fields = new List<(int, byte[])>();
        int at = 0;
        while (at < data.Length) {
            int key = ReadNumber(data, ref at);
            switch (key & 7) {
                case 0: ReadNumber(data, ref at); break;
                case 1: at += 8; break;
                case 2:
                    int length = ReadNumber(data, ref at);
                    fields.Add((key >> 3, data.AsSpan(at, length).ToArray()));
                    at += length;
                    break;
                case 5: at += 4; break;
                default: throw new InvalidDataException("Unexpected protobuf wire type");
            }
        }
        return fields;
    }

    public static void Convert(string input, string output) {
        byte[] graph = Fields(File.ReadAllBytes(input)).Single(f => f.Id == 7).Bytes;
        var graphFields = Fields(graph);
        var tensors = graphFields.Where(f => f.Id == 5).Select(f => Fields(f.Bytes))
            .ToDictionary(f => Encoding.UTF8.GetString(f.Single(t => t.Id == 8).Bytes));
        var ops = graphFields.Where(f => f.Id == 1).Select(f => Fields(f.Bytes)).ToArray();
        var convs = ops.Where(n => Encoding.UTF8.GetString(n.Single(f => f.Id == 4).Bytes) == "Conv").ToArray();
        int[][] shapes = { new[] {5,1,64}, new[] {3,64,64}, new[] {3,64,32}, new[] {3,32,9} };
        if (convs.Length != shapes.Length) throw new InvalidDataException("Unexpected graph");
        using var bytes = new MemoryStream();
        using var writer = new BinaryWriter(bytes);
        writer.Write(new byte[] {77,76,83,82,2,0,0,0});
        for (int i = 0; i < convs.Length; ++i) {
            var args = convs[i].Where(f => f.Id == 1).Select(f => Encoding.UTF8.GetString(f.Bytes)).ToArray();
            byte[] weights = tensors[args[1]].Single(f => f.Id == 9).Bytes;
            byte[] bias = tensors[args[2]].Single(f => f.Id == 9).Bytes;
            int k = shapes[i][0], inputs = shapes[i][1], outputs = shapes[i][2];
            if (weights.Length != 4*k*k*inputs*outputs || bias.Length != 4*outputs)
                throw new InvalidDataException("Unexpected convolution");
            // ONNX OIHW to native HWIO so each pixel updates adjacent output channels.
            for (int y = 0; y < k; ++y)
                for (int x = 0; x < k; ++x)
                    for (int c = 0; c < inputs; ++c)
                        for (int o = 0; o < outputs; ++o)
                            writer.Write(weights, (((o*inputs+c)*k+y)*k+x)*4, 4);
            writer.Write(bias);
        }
        Console.WriteLine(String.Join(", ", ops.Select(n => Encoding.UTF8.GetString(n.Single(f => f.Id == 4).Bytes))));
        File.WriteAllBytes(output, bytes.ToArray());
    }
}
"@
[EspcnWeights]::Convert((Resolve-Path $InputModel).Path,[IO.Path]::GetFullPath($OutputModel))
