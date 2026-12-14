import AppKit

for size in [16,32,128,256,512] {
    for scale in [1,2] {
        let n = size * scale
        let bitmap = NSBitmapImageRep(bitmapDataPlanes:nil, pixelsWide:n, pixelsHigh:n, bitsPerSample:8,
            samplesPerPixel:4, hasAlpha:true, isPlanar:false, colorSpaceName:.deviceRGB, bytesPerRow:0, bitsPerPixel:0)!
        NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep:bitmap)
        let f = CGFloat(n) / 1024
        NSGraphicsContext.current!.cgContext.scaleBy(x:f,y:f)
        let shape = NSBezierPath(roundedRect:NSRect(x:72,y:72,width:880,height:880),xRadius:198,yRadius:198)
        let dark = NSColor(srgbRed:0.045,green:0.085,blue:0.14,alpha:1)
        NSGradient(starting:NSColor(srgbRed:0.13,green:0.22,blue:0.31,alpha:1),ending:dark)!.draw(in:shape,angle:-90)
        let path = NSBezierPath()
        path.move(to:NSPoint(x:284,y:726))
        path.line(to:NSPoint(x:730,y:726))
        path.line(to:NSPoint(x:294,y:298))
        path.line(to:NSPoint(x:740,y:298))
        path.lineWidth = 84
        path.lineJoinStyle = .round
        path.lineCapStyle = .round
        let mint = NSColor(srgbRed:0.38,green:0.93,blue:0.74,alpha:1)
        mint.setStroke()
        path.stroke()
        for (x,y) in [(284,726),(740,298)] {
            mint.setFill()
            NSBezierPath(ovalIn:NSRect(x:x-91,y:y-91,width:182,height:182)).fill()
            dark.setFill()
            NSBezierPath(ovalIn:NSRect(x:x-38,y:y-38,width:76,height:76)).fill()
        }
        let suffix = scale == 1 ? "" : "@2x"
        let file = "build/ZGit.iconset/icon_\(size)x\(size)\(suffix).png"
        try bitmap.representation(using:.png,properties:[:])!.write(to:URL(fileURLWithPath:file))
    }
}
