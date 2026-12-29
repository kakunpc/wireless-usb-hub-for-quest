# Run from the repository root with bash.
z=vendor/zstd-1.6.0/lib
l=vendor/lz4-1.12.0/lib
sources=(-Icodec -I"$z" -I"$l" -DZSTD_DISABLE_ASM=1 -DZSTD_LEGACY_SUPPORT=0
         codec/record.c "$l/lz4.c" "$z"/{common,compress,decompress}/*.c)
