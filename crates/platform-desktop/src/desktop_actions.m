#import <AppKit/AppKit.h>
#import <ApplicationServices/ApplicationServices.h>

// The Majiro face editor has just two commands for its foreground text editor.
void mj_editor_paste(bool usePaste) {
    @autoreleasepool {
        NSRunningApplication *editor = NSWorkspace.sharedWorkspace.frontmostApplication;
        if (!editor || editor.processIdentifier == NSProcessInfo.processInfo.processIdentifier ||
            !AXIsProcessTrusted())
            return;
        // Send the fixed editor shortcut to the text control that owns keyboard
        // focus. A focus change never redirects it to a different application.
        AXUIElementRef app = AXUIElementCreateApplication(editor.processIdentifier);
        CFTypeRef focus = NULL, role = NULL;
        if (!app)
            return;
        AXUIElementCopyAttributeValue(app, kAXFocusedUIElementAttribute, &focus);
        if (focus && CFGetTypeID(focus) == AXUIElementGetTypeID())
            AXUIElementCopyAttributeValue((AXUIElementRef)focus, kAXRoleAttribute, &role);
        bool editable = role && (CFEqual(role, kAXTextAreaRole) || CFEqual(role, kAXTextFieldRole));
        if (role)
            CFRelease(role);
        if (focus)
            CFRelease(focus);
        CFRelease(app);
        if (!editable)
            return;
        CGKeyCode key = usePaste ? 9 : 101; // ANSI V or F9
        CGEventRef down = CGEventCreateKeyboardEvent(NULL, key, true);
        CGEventRef up = CGEventCreateKeyboardEvent(NULL, key, false);
        if (down && up) {
            CGEventSetFlags(down, usePaste ? kCGEventFlagMaskCommand : 0);
            CGEventSetFlags(up, usePaste ? kCGEventFlagMaskCommand : 0);
            CGEventPostToPid(editor.processIdentifier, down);
            CGEventPostToPid(editor.processIdentifier, up);
        }
        if (down)
            CFRelease(down);
        if (up)
            CFRelease(up);
    }
}

int mj_desktop_picture(const char *path, int mode) {
    @autoreleasepool {
        if (![NSThread isMainThread])
            return 2;
        NSString *source = [[NSFileManager defaultManager] stringWithFileSystemRepresentation:path
                                                                                       length:strlen(path)];
        NSURL *original = [NSURL fileURLWithPath:source];
        NSImage *image = [[NSImage alloc] initWithContentsOfURL:original];
        if (!image || image.size.width <= 0 || image.size.height <= 0)
            return 1;
        for (NSScreen *screen in NSScreen.screens) {
            NSURL *url = original;
            if (mode == 1) {
                NSSize size = screen.frame.size;
                NSImage *tiled = [[NSImage alloc] initWithSize:size];
                [tiled lockFocus];
                [[NSColor colorWithPatternImage:image] setFill];
                NSRectFill(NSMakeRect(0, 0, size.width, size.height));
                [tiled unlockFocus];
                NSURL *dir = [[[NSFileManager defaultManager] URLsForDirectory:NSApplicationSupportDirectory
                                                                     inDomains:NSUserDomainMask]
                                  .firstObject URLByAppendingPathComponent:@"Aether/Majiro/Wallpaper"
                                                               isDirectory:YES];
                if (![[NSFileManager defaultManager] createDirectoryAtURL:dir
                                              withIntermediateDirectories:YES
                                                               attributes:nil
                                                                    error:nil])
                    return 2;
                url = [dir URLByAppendingPathComponent:[NSString stringWithFormat:@"tile-%.0fx%.0f.tiff",
                                                                                  size.width, size.height]];
                if (![tiled.TIFFRepresentation writeToURL:url atomically:YES])
                    return 2;
            }
            NSDictionary *options = @{
                NSWorkspaceDesktopImageScalingKey :
                    @(mode == 2 ? NSImageScaleAxesIndependently : NSImageScaleNone),
                NSWorkspaceDesktopImageAllowClippingKey : @NO
            };
            if (![NSWorkspace.sharedWorkspace setDesktopImageURL:url
                                                       forScreen:screen
                                                         options:options
                                                           error:nil])
                return 2;
        }
        return 0;
    }
}
