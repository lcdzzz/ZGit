#import "messages.h"
#import <AppKit/AppKit.h>

typedef struct {
    NSUInteger start, left, leftEnd, right, rightEnd, end;
} ZBlock;
typedef struct {
    ZBlock block;
    NSUInteger index, count, invalid;
} ZSelection;
extern ZSelection zgit_block(const char *, NSUInteger, NSUInteger, int);

@interface ZEditor : NSTextView
@property(nonatomic,copy) NSString *a;
@property(nonatomic,copy) NSString *b;
@property(nonatomic,copy) NSString *merged;
@property(nonatomic,copy) NSString *placeholder;
@property(nonatomic) NSUInteger markerWidth;
@property(nonatomic) ZSelection conflict;
@property(nonatomic,weak) NSButton *save;
@property(nonatomic,weak) NSTextField *progress;
@property(nonatomic,copy) NSArray<NSButton *> *blockButtons;
@property(nonatomic,weak) ZEditor *leftView;
@property(nonatomic,weak) ZEditor *rightView;
- (void)refreshBlocks:(NSUInteger)cursor step:(int)step scroll:(BOOL)scroll;
@end

@implementation ZEditor
- (void)drawRect:(NSRect)rect {
    [super drawRect:rect];
    if (self.placeholder && !self.string.length) {
        [self.placeholder drawAtPoint:NSMakePoint(9,4) withAttributes:@{NSFontAttributeName:self.font,
            NSForegroundColorAttributeName:NSColor.secondaryLabelColor}];
    }
}
- (void)didChangeText {
    [super didChangeText];
    if (self.placeholder) self.needsDisplay = YES;
    if (self.markerWidth) [self refreshBlocks:self.selectedRange.location step:0 scroll:NO];
}
- (void)finishMerge:(NSButton *)button {
    if (button == self.save && (!self.save.enabled || self.conflict.count || self.conflict.invalid)) return;
    [NSApp stopModalWithCode:button == self.save ? NSModalResponseOK : NSModalResponseCancel];
}
- (void)mouseDown:(NSEvent *)event {
    [super mouseDown:event];
    if (self.markerWidth) [self refreshBlocks:self.selectedRange.location step:0 scroll:NO];
}
- (void)highlightSide:(NSString *)text color:(NSColor *)color scroll:(BOOL)scroll {
    NSLayoutManager *layout = self.layoutManager;
    [layout removeTemporaryAttribute:NSBackgroundColorAttributeName forCharacterRange:NSMakeRange(0,self.string.length)];
    if (!text.length) return;
    NSRange range = [self.string rangeOfString:text options:NSLiteralSearch];
    if (range.location == NSNotFound) return;
    NSRange rest = NSMakeRange(NSMaxRange(range),self.string.length-NSMaxRange(range));
    if ([self.string rangeOfString:text options:NSLiteralSearch range:rest].location != NSNotFound) return;
    [layout addTemporaryAttribute:NSBackgroundColorAttributeName value:color forCharacterRange:range];
    if (scroll) [self scrollRangeToVisible:range];
}
- (void)refreshBlocks:(NSUInteger)cursor step:(int)step scroll:(BOOL)scroll {
    NSString *value = self.string;
    const char *utf8 = value.UTF8String;
    ZSelection selection = zgit_block(utf8,self.markerWidth,cursor,step);
    if (!utf8 || strlen(utf8) != [value lengthOfBytesUsingEncoding:NSUTF8StringEncoding]) {
        selection = (ZSelection){.invalid = 1};
    }
    self.conflict = selection;
    self.save.enabled = !selection.invalid && !selection.count;
    for (NSButton *b in self.blockButtons) b.enabled = selection.count && (b.tag > 2 || selection.count > 1);
    self.progress.stringValue = selection.invalid ? ZG_block_invalid :
        selection.count ? [NSString stringWithFormat:ZG_block_progress,selection.index,selection.count] : ZG_block_done;
    [self.layoutManager removeTemporaryAttribute:NSBackgroundColorAttributeName forCharacterRange:NSMakeRange(0,self.string.length)];
    ZBlock block = selection.block;
    NSRange left = NSMakeRange(block.left,block.leftEnd-block.left);
    NSRange right = NSMakeRange(block.right,block.rightEnd-block.right);
    NSColor *blue = [NSColor.systemBlueColor colorWithAlphaComponent:0.18];
    NSColor *green = [NSColor.systemGreenColor colorWithAlphaComponent:0.18];
    [self.leftView highlightSide:[self.string substringWithRange:left] color:blue scroll:scroll];
    [self.rightView highlightSide:[self.string substringWithRange:right] color:green scroll:scroll];
    if (!selection.count) return;
    NSRange all = NSMakeRange(block.start,block.end-block.start);
    [self.layoutManager addTemporaryAttribute:NSBackgroundColorAttributeName
        value:[NSColor.systemOrangeColor colorWithAlphaComponent:0.12] forCharacterRange:all];
    if (left.length) [self.layoutManager addTemporaryAttribute:NSBackgroundColorAttributeName value:blue forCharacterRange:left];
    if (right.length) [self.layoutManager addTemporaryAttribute:NSBackgroundColorAttributeName value:green forCharacterRange:right];
    if (scroll) {
        self.selectedRange = NSMakeRange(block.start,0);
        [self scrollRangeToVisible:all];
    }
}
- (void)chooseBlock:(NSButton *)button {
    ZSelection selection = self.conflict;
    if (!selection.count) return;
    ZBlock block = selection.block;
    if (button.tag <= 2) {
        [self refreshBlocks:block.start step:button.tag == 1 ? -1 : 1 scroll:YES];
        return;
    }
    NSString *left = [self.string substringWithRange:NSMakeRange(block.left,block.leftEnd-block.left)];
    NSString *right = [self.string substringWithRange:NSMakeRange(block.right,block.rightEnd-block.right)];
    NSString *result = button.tag == 3 ? left : button.tag == 4 ? right : [left stringByAppendingString:right];
    [self.window makeFirstResponder:self];
    [self breakUndoCoalescing];
    [self insertText:result replacementRange:NSMakeRange(block.start,block.end-block.start)];
    [self breakUndoCoalescing];
    [self refreshBlocks:block.start+result.length step:0 scroll:YES];
}
- (BOOL)performKeyEquivalent:(NSEvent *)e {
    if ((e.modifierFlags & NSEventModifierFlagCommand) != 0) {
        NSDictionary *commands = @{@"c":@"copy:",@"x":@"cut:",@"v":@"paste:",@"a":@"selectAll:"};
        NSString *action = commands[e.charactersIgnoringModifiers.lowercaseString];
        if (action) return [NSApp sendAction:NSSelectorFromString(action) to:self from:self];
        if ([e.charactersIgnoringModifiers.lowercaseString isEqual:@"z"]) {
            if (e.modifierFlags & NSEventModifierFlagShift) [self.undoManager redo];
            else [self.undoManager undo];
            if (self.markerWidth) [self refreshBlocks:self.selectedRange.location step:0 scroll:NO];
            return YES;
        }
    }
    return [super performKeyEquivalent:e];
}
- (void)choose:(NSButton *)button {
    NSString *s = button.tag == 1 ? self.a : button.tag == 2 ? self.b : self.merged;
    [self.window makeFirstResponder:self];
    [self breakUndoCoalescing];
    [self insertText:s replacementRange:NSMakeRange(0,self.string.length)];
    [self breakUndoCoalescing];
}
@end

static ZEditor *editor(NSView *parent, CGFloat x, CGFloat width, CGFloat height, NSString *title, NSString *text, BOOL writable) {
    NSTextField *label = [NSTextField labelWithString:title];
    label.frame = NSMakeRect(x,height+7,width,21);
    label.font = [NSFont boldSystemFontOfSize:13];
    [parent addSubview:label];
    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(x,0,width,height)];
    scroll.hasVerticalScroller = YES;
    scroll.borderType = NSBezelBorder;
    ZEditor *view = [[ZEditor alloc] initWithFrame:NSMakeRect(0,0,width,height)];
    view.font = [NSFont monospacedSystemFontOfSize:13 weight:NSFontWeightRegular];
    view.richText = NO;
    view.allowsUndo = YES;
    view.editable = writable;
    view.automaticQuoteSubstitutionEnabled = NO;
    view.automaticDashSubstitutionEnabled = NO;
    view.automaticTextReplacementEnabled = NO;
    view.automaticSpellingCorrectionEnabled = NO;
    view.textContainerInset = NSMakeSize(8,8);
    view.string = text;
    view.accessibilityLabel = title;
    scroll.documentView = view;
    [parent addSubview:scroll];
    return view;
}

static char *mergeDialog(NSView *box, ZEditor *edit, NSDictionary *d) {
    CGFloat w = box.frame.size.width + 32;
    CGFloat h = box.frame.size.height + 100;
    NSPanel *panel = [[NSPanel alloc] initWithContentRect:NSMakeRect(0,0,w,h)
        styleMask:NSWindowStyleMaskTitled backing:NSBackingStoreBuffered defer:YES];
    panel.title = d[@"title"];
    panel.releasedWhenClosed = NO;
    panel.hidesOnDeactivate = NO;
    panel.animationBehavior = NSWindowAnimationBehaviorNone;
    NSTextField *hint = [NSTextField labelWithString:d[@"detail"]];
    hint.frame = NSMakeRect(16,h-34,w-32,22);
    hint.textColor = NSColor.secondaryLabelColor;
    [panel.contentView addSubview:hint];
    [box setFrameOrigin:NSMakePoint(16,56)];
    [panel.contentView addSubview:box];
    NSButton *save = [NSButton buttonWithTitle:d[@"ok"] target:edit action:@selector(finishMerge:)];
    save.frame = NSMakeRect(w-170,12,158,30);
    save.keyEquivalent = @"\r";
    save.keyEquivalentModifierMask = NSEventModifierFlagCommand;
    [panel.contentView addSubview:save];
    NSButton *cancel = [NSButton buttonWithTitle:ZG_cancel target:edit action:@selector(finishMerge:)];
    cancel.frame = NSMakeRect(w-280,12,104,30);
    cancel.keyEquivalent = @"\033";
    cancel.keyEquivalentModifierMask = 0;
    [panel.contentView addSubview:cancel];
    edit.save = save;
    panel.initialFirstResponder = edit;
    [panel center];
    [edit refreshBlocks:0 step:0 scroll:YES];
    NSModalResponse result = [NSApp runModalForWindow:panel];
    [panel orderOut:nil];
    if (result != NSModalResponseOK || edit.conflict.invalid || edit.conflict.count) return NULL;
    return strdup(edit.string.UTF8String);
}

extern char *zgit_plan(NSDictionary *spec);
char *zgit_panel(const char *json) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp activateIgnoringOtherApps:YES];
        NSDictionary *d = [NSJSONSerialization JSONObjectWithData:[NSData dataWithBytes:json length:strlen(json)] options:0 error:nil];
        NSString *kind = d[@"kind"];
        if ([kind isEqual:@"plan"]) return zgit_plan(d);
        NSAlert *alert = [NSAlert new];
        alert.messageText = d[@"title"];
        alert.informativeText = d[@"detail"] ?: @"";
        [alert addButtonWithTitle:d[@"ok"] ?: ZG_heading_ok];
        if (![kind isEqual:@"notice"]) [alert addButtonWithTitle:ZG_cancel];
        ZEditor *edit = nil;
        NSTextField *field = nil;
        NSPopUpButton *choices = nil;
        if ([kind isEqual:@"review"]) {
            CGFloat width = MIN(680, NSScreen.mainScreen.visibleFrame.size.width - 160);
            CGFloat height = MIN(350, NSScreen.mainScreen.visibleFrame.size.height - 380);
            NSView *box = [[NSView alloc] initWithFrame:NSMakeRect(0,0,width,height+72)];
            editor(box,0,width,height,d[@"label"],d[@"value"],NO);
            choices = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(0,height+34,width,30) pullsDown:NO];
            [choices addItemsWithTitles:d[@"choices"]];
            [box addSubview:choices];
            alert.accessoryView = box;
            alert.window.initialFirstResponder = choices;
        } else if ([kind isEqual:@"secret"]) {
            field = [[NSSecureTextField alloc] initWithFrame:NSMakeRect(0,0,360,26)];
            alert.accessoryView = field;
            alert.window.initialFirstResponder = field;
        } else if (d[@"value"]) {
            BOOL merge = [kind isEqual:@"merge"];
            CGFloat w = merge ? MIN(976,NSScreen.mainScreen.visibleFrame.size.width-76) : 540;
            CGFloat h = merge ? MIN(392,NSScreen.mainScreen.visibleFrame.size.height-276) : [kind isEqual:@"short"] ? 52 : 260;
            NSView *box = [[NSView alloc] initWithFrame:NSMakeRect(0,0,w,h+(merge?104:32))];
            CGFloat col = merge ? (w-16)/3 : w;
            edit = editor(box,merge?col+8:0,col,h,d[@"label"] ?: @"",d[@"value"],![kind isEqual:@"notice"] && ![kind isEqual:@"preview"]);
            if (merge) {
                edit.leftView = editor(box,0,col,h,d[@"left"],d[@"a"],NO);
                edit.rightView = editor(box,2*col+16,col,h,d[@"right"],d[@"b"],NO);
                edit.a = d[@"a"];
                edit.b = d[@"b"];
                edit.merged = [d[@"magic"] isKindOfClass:NSString.class] ? d[@"magic"] : nil;
                edit.markerWidth = [d[@"width"] unsignedIntegerValue];
                NSTextField *progress = [NSTextField labelWithString:@""];
                progress.frame = NSMakeRect(2,h+72,250,20);
                progress.font = [NSFont boldSystemFontOfSize:13];
                [box addSubview:progress];
                edit.progress = progress;
                NSArray *labels = @[ZG_block_previous,ZG_block_next,ZG_block_left,ZG_block_right,ZG_block_both];
                NSMutableArray *controls = [NSMutableArray array];
                for (NSUInteger i=0;i<labels.count;i++) {
                    NSButton *b = [NSButton buttonWithTitle:labels[i] target:edit action:@selector(chooseBlock:)];
                    b.frame = NSMakeRect(i*106,h+31,104,28);
                    b.tag = i+1;
                    [box addSubview:b];
                    [controls addObject:b];
                }
                edit.blockButtons = controls;
                NSArray *buttons = @[ZG_whole_left,ZG_whole_right,ZG_auto_merge];
                for (int i=0;i<(edit.merged?3:2);i++) {
                    NSButton *b = [NSButton buttonWithTitle:buttons[i] target:edit action:@selector(choose:)];
                    b.frame = NSMakeRect(w-160*((edit.merged?3:2)-i),h+66,158,28);
                    b.tag = i+1;
                    [box addSubview:b];
                }
                return mergeDialog(box,edit,d);
            }
            alert.accessoryView = box;
            alert.window.initialFirstResponder = edit;
        }
        if (alert.runModal != NSAlertFirstButtonReturn) return NULL;
        if (choices) return strdup(@(choices.indexOfSelectedItem).stringValue.UTF8String);
        return strdup((edit ? edit.string : field ? field.stringValue : @"ok").UTF8String);
    }
}

#import <mach/mach.h>
uint64_t zgit_footprint(void) {
    task_vm_info_data_t info = {0};
    mach_msg_type_number_t count = TASK_VM_INFO_COUNT;
    if (task_info(mach_task_self(), TASK_VM_INFO, (task_info_t)&info, &count) != KERN_SUCCESS) return 0;
    return info.phys_footprint;
}


void *zgit_message_create(void) {
    NSView *holder = [[NSView alloc] initWithFrame:NSMakeRect(0,0,300,110)];
    ZEditor *view = editor(holder,0,300,110,ZG_commit_message,@"",YES);
    NSScrollView *scroll = view.enclosingScrollView;
    [scroll removeFromSuperview];
    scroll.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
    scroll.borderType = NSNoBorder;
    view.font = [NSFont systemFontOfSize:13];
    view.textColor = NSColor.labelColor;
    view.backgroundColor = [NSColor colorWithSRGBRed:0.118 green:0.122 blue:0.133 alpha:1];
    view.insertionPointColor = NSColor.whiteColor;
    view.autoresizingMask = NSViewWidthSizable;
    view.textContainer.widthTracksTextView = YES;
    view.verticallyResizable = YES;
    view.horizontallyResizable = NO;
    return (__bridge_retained void *)scroll;
}

void zgit_message_release(void *ptr) {
    CFRelease(ptr);
}

char *zgit_message_get(void *ptr) {
    NSScrollView *scroll = (__bridge NSScrollView *)ptr;
    NSTextView *view = scroll.documentView;
    return strdup(view.string.UTF8String);
}

void zgit_message_set(void *ptr, const char *value) {
    NSScrollView *scroll = (__bridge NSScrollView *)ptr;
    NSTextView *view = scroll.documentView;
    [view.undoManager removeAllActionsWithTarget:view];
    view.string = [NSString stringWithUTF8String:value];
    [view setSelectedRange:NSMakeRange(view.string.length,0)];
}

#import <QuartzCore/CAMetalLayer.h>
static void limitBuffers(CALayer *layer) {
    if ([layer isKindOfClass:CAMetalLayer.class]) {
        ((CAMetalLayer *)layer).maximumDrawableCount = 2;
    }
    for (CALayer *child in layer.sublayers) limitBuffers(child);
}

void *zgit_search_create(void) {
    void *ptr = zgit_message_create();
    NSScrollView *scroll = (__bridge NSScrollView *)ptr;
    ZEditor *view = scroll.documentView;
    view.placeholder = ZG_log_search;
    view.accessibilityLabel = ZG_log_search;
    view.textContainerInset = NSMakeSize(4,4);
    view.textContainer.maximumNumberOfLines = 1;
    view.textContainer.widthTracksTextView = NO;
    view.textContainer.containerSize = NSMakeSize(CGFLOAT_MAX, 24);
    view.horizontallyResizable = YES;
    view.verticallyResizable = NO;
    view.maxSize = NSMakeSize(CGFLOAT_MAX, 24);
    view.minSize = NSMakeSize(0,24);
    view.autoresizingMask = NSViewHeightSizable;
    view.frame = NSMakeRect(0,0,300,24);
    scroll.hasVerticalScroller = NO;
    dispatch_async(dispatch_get_main_queue(), ^{
        limitBuffers(scroll.window.contentView.layer);
    });
    return ptr;
}
void zgit_search_focus(void *ptr) {
    NSScrollView *scroll = (__bridge NSScrollView *)ptr;
    NSTextView *view = scroll.documentView;
    dispatch_async(dispatch_get_main_queue(), ^{
        [view.window makeFirstResponder:view];
        [view selectAll:nil];
    });
}

@interface ZLogMenu : NSObject
@property(nonatomic) NSInteger choice;
@end
@implementation ZLogMenu
- (void)pick:(NSMenuItem *)item { self.choice = item.tag; }
@end
NSInteger zgit_log_menu(BOOL trusted, BOOL merge, BOOL comparing) {
    ZLogMenu *delegate = [ZLogMenu new];
    NSMenu *menu = [NSMenu new];
    NSArray *labels = @[ZG_log_copy, comparing ? ZG_log_stop : ZG_log_base, ZG_log_filter_author,
                        ZG_log_branch_from, ZG_log_pick, ZG_log_revert, ZG_reset_staged, ZG_log_rebase_from, ZG_log_reword, ZG_log_containing];
    for (NSUInteger i = 0; i < (trusted ? labels.count : 2); i++) {
        if (merge && (i == 4 || i == 5 || i == 7 || i == 8)) continue;
        if (i == 3 || i == 7) [menu addItem:NSMenuItem.separatorItem];
        NSMenuItem *item = [menu addItemWithTitle:labels[i] action:@selector(pick:) keyEquivalent:@""];
        item.target = delegate;
        item.tag = i + 1;
    }
    [menu popUpMenuPositioningItem:nil atLocation:NSEvent.mouseLocation inView:nil];
    return delegate.choice;
}

NSInteger zgit_choices(const char *json) {
    @autoreleasepool {
        NSData *input = [NSData dataWithBytes:json length:strlen(json)];
        NSArray *labels = [NSJSONSerialization JSONObjectWithData:input options:0 error:nil];
        ZLogMenu *delegate = [ZLogMenu new];
        NSMenu *menu = [NSMenu new];
        for (NSUInteger i = 0; i < labels.count; i++) {
            NSString *label = labels[i];
            if (!label.length) {
                [menu addItem:NSMenuItem.separatorItem];
                continue;
            }
            NSMenuItem *item = [menu addItemWithTitle:label action:@selector(pick:) keyEquivalent:@""];
            item.target = delegate;
            item.tag = i + 1;
        }
        [menu popUpMenuPositioningItem:nil atLocation:NSEvent.mouseLocation inView:nil];
        return delegate.choice;
    }
}
