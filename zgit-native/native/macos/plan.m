#import <AppKit/AppKit.h>
#import "messages.h"

@interface ZPlan : NSObject<NSTableViewDataSource, NSTableViewDelegate>
@property(nonatomic,copy) NSArray<NSDictionary *> *original;
@property(nonatomic,strong) NSMutableArray<NSDictionary *> *rows;
@property(nonatomic,strong) NSTableView *table;
@property(nonatomic,strong) NSTextField *hint;
@property(nonatomic,strong) NSButton *up;
@property(nonatomic,strong) NSButton *down;
@property(nonatomic,strong) NSButton *apply;
@end

@implementation ZPlan
- (NSInteger)numberOfRowsInTableView:(NSTableView *)table {
    return self.rows.count;
}

- (NSView *)tableView:(NSTableView *)table viewForTableColumn:(NSTableColumn *)column row:(NSInteger)index {
    NSDictionary *row = self.rows[index];
    NSString *key = column.identifier;
    NSInteger op = [row[@"op"] integerValue];
    if ([key isEqual:@"op"]) {
        NSPopUpButton *popup = [table makeViewWithIdentifier:key owner:self];
        if (!popup) {
            popup = [[NSPopUpButton alloc] initWithFrame:NSMakeRect(0,0,120,26) pullsDown:NO];
            popup.identifier = key;
            [popup addItemsWithTitles:@[ZG_plan_pick,ZG_plan_reword,ZG_plan_stop,ZG_plan_squash,ZG_plan_fixup,ZG_plan_remove]];
            popup.target = self;
            popup.action = @selector(change:);
        }
        [popup selectItemAtIndex:op];
        popup.accessibilityLabel = [NSString stringWithFormat:@"%@ %@",ZG_plan_action,row[@"hash"]];
        popup.tag = index;
        return popup;
    }
    NSTextField *text = [table makeViewWithIdentifier:key owner:self];
    if (!text) {
        text = [NSTextField labelWithString:@""];
        text.identifier = key;
        text.lineBreakMode = NSLineBreakByTruncatingTail;
        text.autoresizingMask = NSViewWidthSizable;
    }
    NSFontWeight weight = op == 0 ? NSFontWeightRegular : NSFontWeightSemibold;
    NSFont *font = [key isEqual:@"hash"] ? [NSFont monospacedSystemFontOfSize:12 weight:weight]
                                          : [NSFont systemFontOfSize:13 weight:weight];
    text.attributedStringValue = [[NSAttributedString alloc] initWithString:row[key] attributes:@{
        NSFontAttributeName:font, NSStrikethroughStyleAttributeName:@(op == 5 ? NSUnderlineStyleSingle : NSUnderlineStyleNone)
    }];
    text.toolTip = row[key];
    return text;
}

- (void)refresh {
    NSInteger i = self.table.selectedRow;
    self.up.enabled = i > 0;
    self.down.enabled = i >= 0 && i + 1 < (NSInteger)self.rows.count;
    BOOL valid = YES, kept = NO;
    for (NSDictionary *row in self.rows) {
        NSInteger op = [row[@"op"] integerValue];
        if (!kept && (op == 3 || op == 4)) valid = NO;
        if (op != 5) kept = YES;
    }
    self.apply.enabled = kept && valid;
    NSArray *notes = @[ZG_plan_pick_help,ZG_plan_reword_help,ZG_plan_stop_help,ZG_plan_squash_help,ZG_plan_fixup_help,ZG_plan_remove_help];
    self.hint.stringValue = !self.apply.enabled ? ZG_plan_invalid : i < 0 ? ZG_plan_help : notes[[self.rows[i][@"op"] integerValue]];
    self.hint.textColor = self.apply.enabled ? NSColor.secondaryLabelColor : NSColor.systemRedColor;
}

- (void)tableViewSelectionDidChange:(NSNotification *)notification {
    [self refresh];
}

- (void)select:(NSInteger)i {
    [self.table selectRowIndexes:[NSIndexSet indexSetWithIndex:i] byExtendingSelection:NO];
    [self.table scrollRowToVisible:i];
    [self refresh];
}

- (void)change:(NSPopUpButton *)popup {
    NSInteger i = popup.tag;
    NSMutableDictionary *row = [self.rows[i] mutableCopy];
    row[@"op"] = @(popup.indexOfSelectedItem);
    self.rows[i] = row;
    [self.table reloadDataForRowIndexes:[NSIndexSet indexSetWithIndex:i]
        columnIndexes:[NSIndexSet indexSetWithIndexesInRange:NSMakeRange(1,2)]];
    [self select:i];
}

- (void)move:(NSButton *)sender {
    NSInteger i = self.table.selectedRow;
    NSInteger j = i + (sender == self.up ? -1 : 1);
    if (i < 0 || j < 0 || j >= (NSInteger)self.rows.count) return;
    [self.rows exchangeObjectAtIndex:i withObjectAtIndex:j];
    [self.table reloadData];
    [self select:j];
}

- (void)reset:(NSButton *)sender {
    self.rows = [self.original mutableCopy];
    [self.table reloadData];
    [self select:0];
}

- (void)finish:(NSButton *)sender {
    if (sender == self.apply && !self.apply.enabled) return;
    [NSApp stopModalWithCode:sender == self.apply ? NSModalResponseOK : NSModalResponseCancel];
}
@end

char *zgit_plan(NSDictionary *spec) {
    CGFloat width = MIN(790,NSScreen.mainScreen.visibleFrame.size.width-70);
    CGFloat rows = [spec[@"rows"] count];
    CGFloat height = MIN(MIN(530,MAX(313,174+rows*36)),NSScreen.mainScreen.visibleFrame.size.height-110);
    NSPanel *panel = [[NSPanel alloc] initWithContentRect:NSMakeRect(0,0,width,height)
        styleMask:NSWindowStyleMaskTitled backing:NSBackingStoreBuffered defer:YES];
    panel.title = spec[@"title"];
    panel.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
    panel.releasedWhenClosed = NO;
    panel.hidesOnDeactivate = NO;
    panel.animationBehavior = NSWindowAnimationBehaviorNone;
    NSView *box = panel.contentView;
    ZPlan *plan = [ZPlan new];
    plan.original = spec[@"rows"];
    plan.rows = [plan.original mutableCopy];
    NSTextField *note = [NSTextField labelWithString:ZG_plan_help];
    note.frame = NSMakeRect(18,height-34,width-36,20);
    [box addSubview:note];
    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(16,94,width-32,height-139)];
    scroll.borderType = NSBezelBorder;
    scroll.hasVerticalScroller = YES;
    NSTableView *table = [[NSTableView alloc] initWithFrame:scroll.bounds];
    plan.table = table;
    table.rowHeight = 32;
    table.usesAlternatingRowBackgroundColors = YES;
    table.allowsColumnReordering = NO;
    table.allowsEmptySelection = NO;
    table.columnAutoresizingStyle = NSTableViewLastColumnOnlyAutoresizingStyle;
    NSArray *keys = @[@"op",@"hash",@"subject"];
    NSArray *titles = @[ZG_plan_action,ZG_plan_id,ZG_plan_subject];
    for (NSInteger i=0;i<3;i++) {
        NSTableColumn *column = [[NSTableColumn alloc] initWithIdentifier:keys[i]];
        column.title = titles[i];
        column.width = i == 0 ? 128 : i == 1 ? 104 : width-300;
        column.minWidth = i == 0 ? 110 : 72;
        [table addTableColumn:column];
    }
    table.delegate = plan;
    table.dataSource = plan;
    scroll.documentView = table;
    [box addSubview:scroll];
    plan.hint = [NSTextField labelWithString:@""];
    plan.hint.frame = NSMakeRect(18,61,width-36,22);
    [box addSubview:plan.hint];
    plan.up = [NSButton buttonWithTitle:ZG_plan_move_up target:plan action:@selector(move:)];
    plan.down = [NSButton buttonWithTitle:ZG_plan_move_down target:plan action:@selector(move:)];
    NSButton *reset = [NSButton buttonWithTitle:ZG_plan_restore target:plan action:@selector(reset:)];
    NSArray *controls = @[plan.up,plan.down,reset];
    for (NSInteger i=0;i<3;i++) {
        NSButton *button = controls[i];
        button.frame = NSMakeRect(12+i*116,15,114,32);
        [box addSubview:button];
    }
    NSButton *cancel = [NSButton buttonWithTitle:ZG_cancel target:plan action:@selector(finish:)];
    cancel.frame = NSMakeRect(width-258,15,100,32);
    cancel.keyEquivalent = @"\033";
    [box addSubview:cancel];
    plan.apply = [NSButton buttonWithTitle:spec[@"ok"] target:plan action:@selector(finish:)];
    plan.apply.frame = NSMakeRect(width-156,15,142,32);
    plan.apply.keyEquivalent = @"\r";
    plan.apply.keyEquivalentModifierMask = NSEventModifierFlagCommand;
    [box addSubview:plan.apply];
    panel.initialFirstResponder = table;
    [panel center];
    [table reloadData];
    [plan select:0];
    NSModalResponse response = [NSApp runModalForWindow:panel];
    [panel orderOut:nil];
    if (response != NSModalResponseOK || !plan.apply.enabled) return NULL;
    NSMutableArray *answer = [NSMutableArray array];
    for (NSDictionary *row in plan.rows) [answer addObject:@[row[@"id"],row[@"op"]]];
    NSData *json = [NSJSONSerialization dataWithJSONObject:answer options:0 error:NULL];
    if (!json) return NULL;
    return strndup(json.bytes,json.length);
}
