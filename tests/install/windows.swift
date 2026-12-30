// Prints the size of each of Margin's windows that is on screen.
import CoreGraphics
let all = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as! [[String: Any]]
for w in all where w[kCGWindowOwnerName as String] as? String == "Margin" && w[kCGWindowLayer as String] as? Int == 0 {
  let b = w[kCGWindowBounds as String] as! [String: Double]
  print(Int(b["Width"]!), Int(b["Height"]!), w[kCGWindowName as String] ?? "")
}
